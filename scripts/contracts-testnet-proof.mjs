#!/usr/bin/env node
// Live testnet proof for all six contracts.
//
// Deploys escrow, vesting, multi-sig wallet, DAO governance, subscription
// payments and marketplace royalties from the release WASMs, runs each one end to end with
// native XLM through the generated TypeScript clients, checks what every
// contract holds at the end, and writes a JSON receipt.
//
//   gh release download v0.2.1 --dir /tmp/forge-wasm
//   (cd packages/typescript-sdk && npm ci && npm run build)
//   node scripts/contracts-testnet-proof.mjs --wasm-dir /tmp/forge-wasm \
//       --release v0.2.1 --receipt docs/testnet/contracts-v0.2.1-receipt.json
//
// For an unreleased build, pass what it is and run only what changed:
//
//   node scripts/contracts-testnet-proof.mjs --wasm-dir target/wasm32v1-none/release \
//       --release develop@<commit> --only vesting --receipt docs/testnet/<file>.json
//
// Needs the Stellar CLI and funded testnet identities <prefix>-deployer,
// -buyer, -seller, -arbiter and -executor (default prefix sf-v020). The
// royalty settlement needs two signatures in one transaction (collection and
// payer), which the CLI cannot add, so every call is signed here with the
// identities' keys, read from the CLI keystore with `stellar keys secret`.
// Use throwaway testnet identities only.

import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";
import {
  Keypair,
  contract,
  escrow,
  vesting,
  multisig,
  dao,
  subscription,
  marketplace,
} from "../packages/typescript-sdk/dist/index.js";

const { values: opts } = parseArgs({
  options: {
    "wasm-dir": { type: "string" },
    receipt: { type: "string" },
    prefix: { type: "string", default: "sf-v020" },
    // What the WASMs are: a release tag, or e.g. "develop@<commit>" for an
    // unreleased build. Recorded in the receipt as is.
    release: { type: "string", default: "v0.2.1" },
    // Comma-separated subset of sections to run (default: all six).
    only: { type: "string" },
  },
});
if (!opts["wasm-dir"] || !opts.receipt) {
  console.error("usage: contracts-testnet-proof.mjs --wasm-dir DIR --receipt FILE [--prefix sf-v020] [--release v0.2.1] [--only vesting,...]");
  process.exit(2);
}
const SECTIONS = ["escrow", "vesting", "multi_sig_wallet", "dao_governance", "subscription_payments", "marketplace_royalties"];
const only = opts.only ? opts.only.split(",").map((name) => name.trim()) : SECTIONS;
for (const name of only) {
  if (!SECTIONS.includes(name)) {
    console.error(`--only: unknown section ${name} (one of ${SECTIONS.join(", ")})`);
    process.exit(2);
  }
}
const run = (name) => only.includes(name);

const PASSPHRASE = "Test SDF Network ; September 2015";
const RPC_URL = "https://soroban-testnet.stellar.org";
const XLM = 10_000_000n;
const ROLES = ["deployer", "buyer", "seller", "arbiter", "executor"];

const stellar = (...args) =>
  execFileSync("stellar", args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();

const keys = Object.fromEntries(
  ROLES.map((role) => [role, Keypair.fromSecret(stellar("keys", "secret", `${opts.prefix}-${role}`))])
);
const addr = Object.fromEntries(ROLES.map((role) => [role, keys[role].publicKey()]));
const TOKEN = stellar("contract", "id", "asset", "--asset", "native", "--network", "testnet");

const sleep = (s) => new Promise((resolve) => setTimeout(resolve, s * 1000));

function balance(id) {
  for (let attempt = 1; ; attempt++) {
    try {
      const out = stellar("contract", "invoke", "--id", TOKEN, "--source", `${opts.prefix}-deployer`,
        "--network", "testnet", "--send=no", "--", "balance", "--id", id);
      return BigInt(out.replaceAll('"', ""));
    } catch (error) {
      if (attempt >= 4) throw error;
    }
  }
}

function deploy(name) {
  const path = join(opts["wasm-dir"], `soroban_forge_${name}.wasm`);
  const sha256 = createHash("sha256").update(readFileSync(path)).digest("hex");
  for (let attempt = 1; ; attempt++) {
    const run = spawnSync("stellar", ["contract", "deploy", "--wasm", path,
      "--source", `${opts.prefix}-deployer`, "--network", "testnet"], { encoding: "utf8" });
    if (run.status === 0) {
      const txs = [...new Set(run.stderr.match(/[0-9a-f]{64}/g) ?? [])].filter((h) => h !== sha256);
      return { contract_id: run.stdout.trim().split("\n").pop(), wasm: `soroban_forge_${name}.wasm`, wasm_sha256: sha256, deploy_txs: txs };
    }
    if (attempt >= 3) throw new Error(`deploy ${name}: ${run.stderr.slice(-600)}`);
  }
}

const client = (Module, contractId, role) =>
  new Module.Client({
    contractId,
    networkPassphrase: PASSPHRASE,
    rpcUrl: RPC_URL,
    publicKey: addr[role],
    ...contract.basicNodeSigner(keys[role], PASSPHRASE),
  });

const json = (value) =>
  JSON.parse(JSON.stringify(value ?? null, (_, v) => (typeof v === "bigint" ? v.toString() : v)));

function unwrap(result) {
  if (result && typeof result === "object" && typeof result.isOk === "function") {
    if (result.isErr()) throw new Error(`contract error ${JSON.stringify(json(result.unwrapErr()))}`);
    return result.unwrap();
  }
  return result;
}

const receipt = {
  network: "testnet",
  date: new Date().toISOString().slice(0, 10),
  release: opts.release,
  token: { asset: "native XLM", contract: TOKEN },
  roles: addr,
  contracts: {},
};

// Send a transaction as `role`, adding signatures from `cosigners` for any
// other address whose authorization the call needs. With `expectError`, the
// call must be refused; the refusal is recorded instead of a transaction.
async function step(section, label, mod, id, role, method, args, { cosigners = [], expectError = false } = {}) {
  const record = { step: label, by: role, call: method };
  for (let attempt = 1; ; attempt++) {
    try {
      const tx = await client(mod, id, role)[method](args);
      for (const cosigner of cosigners) {
        await tx.signAuthEntries({
          address: addr[cosigner],
          signAuthEntry: contract.basicNodeSigner(keys[cosigner], PASSPHRASE).signAuthEntry,
        });
      }
      const sent = await tx.signAndSend();
      const value = unwrap(sent.result);
      if (expectError) throw new Error(`${label}: expected a refusal but the call succeeded`);
      record.result = json(value);
      record.tx = sent.sendTransactionResponse?.hash ?? sent.getTransactionResponse?.txHash;
      break;
    } catch (error) {
      const message = String(error?.message ?? error);
      const code = message.match(/Error\(Contract, #(\d+)\)/) ?? message.match(/"code":\s*(\d+)/);
      if (expectError && !message.startsWith(label)) {
        record.refused = code ? `Error(Contract, #${code[1]})` : message.slice(0, 160);
        break;
      }
      const transient = /timeout|ECONNRESET|fetch failed|503|502|TRY_AGAIN_LATER|txBadSeq/i.test(message);
      if (!transient || attempt >= 4) throw new Error(`${section} / ${label}: ${message.slice(0, 600)}`);
      await sleep(10);
    }
  }
  receipt.contracts[section].steps.push(record);
  console.error(`${section} · ${label}: ${record.tx ?? record.refused}`);
  return record.result;
}

// The subscriber's one-time SEP-41 approve that lets a contract pull from it.
// The token is the native asset contract, which the generated clients do not
// cover, so this goes through the CLI.
async function approve(sectionName, label, role, spender, amount) {
  const latest = await fetch(RPC_URL, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "getLatestLedger" }),
  }).then((res) => res.json());
  const expiration = latest.result.sequence + 50_000;
  const run = spawnSync("stellar", ["contract", "invoke", "--id", TOKEN, "--source", `${opts.prefix}-${role}`,
    "--network", "testnet", "--send=yes", "--", "approve", "--from", addr[role], "--spender", spender,
    "--amount", amount.toString(), "--live_until_ledger", String(expiration)], { encoding: "utf8" });
  if (run.status !== 0) throw new Error(`${sectionName} / ${label}: ${run.stderr.slice(-600)}`);
  const tx = (run.stderr.match(/[0-9a-f]{64}/g) ?? []).pop();
  receipt.contracts[sectionName].steps.push({ step: label, by: role, call: "token approve", result: amount.toString(), tx });
  console.error(`${sectionName} · ${label}: ${tx}`);
}

function section(name, deployment) {
  receipt.contracts[name] = { ...deployment, steps: [], balances: {} };
  receipt.contracts[name].balances.start = balance(deployment.contract_id).toString();
  return deployment.contract_id;
}

// ----------------------------------------------------------------- escrow
if (run("escrow")) {
  const id = section("escrow", deploy("escrow"));
  const amount = 5n * XLM;
  const status = async (escrowId) =>
    unwrap((await client(escrow, id, "buyer").get_escrow({ escrow_id: escrowId })).result).status.tag;
  const open = async (round) => {
    const escrowId = await step("escrow", `${round}: buyer creates a 5 XLM escrow`, escrow, id, "buyer", "create_escrow",
      { buyer: addr.buyer, seller: addr.seller, arbiter: addr.arbiter, token: TOKEN, amount, timeout: 86_400n });
    await step("escrow", `${round}: buyer deposits`, escrow, id, "buyer", "deposit", { escrow_id: escrowId });
    return escrowId;
  };
  const outcomes = {};

  const a = await open("A");
  receipt.contracts.escrow.balances.held_after_deposit_A = balance(id).toString();
  await step("escrow", "A: buyer releases to the seller", escrow, id, "buyer", "release", { escrow_id: a });
  outcomes.A = await status(a);

  const b = await open("B");
  await step("escrow", "B: buyer disputes", escrow, id, "buyer", "dispute", { escrow_id: b, claimant: addr.buyer });
  await step("escrow", "B: release during the dispute is refused", escrow, id, "buyer", "release", { escrow_id: b }, { expectError: true });
  await step("escrow", "B: arbiter resolves for the seller", escrow, id, "arbiter", "resolve", { escrow_id: b, in_favor_of_seller: true });
  outcomes.B = await status(b);

  const c = await open("C");
  await step("escrow", "C: seller disputes", escrow, id, "seller", "dispute", { escrow_id: c, claimant: addr.seller });
  await step("escrow", "C: arbiter resolves for the buyer (refund)", escrow, id, "arbiter", "resolve", { escrow_id: c, in_favor_of_seller: false });
  outcomes.C = await status(c);

  // Review window: the seller asks to be paid; it pays out after the window
  // unless the buyer disputes, or at once if the buyer approves.
  const review = async (round) => {
    const escrowId = await step("escrow", `${round}: buyer creates a 5 XLM escrow with a 60 s review window (the minimum)`, escrow, id, "buyer",
      "create_escrow_with_review",
      { buyer: addr.buyer, seller: addr.seller, arbiter: addr.arbiter, token: TOKEN, amount, timeout: 86_400n, review_period: 60n });
    await step("escrow", `${round}: buyer deposits`, escrow, id, "buyer", "deposit", { escrow_id: escrowId });
    await step("escrow", `${round}: seller requests release`, escrow, id, "seller", "request_release", { escrow_id: escrowId, amount });
    return escrowId;
  };
  const d = await review("D");
  await step("escrow", "D: executing before the window ends is refused", escrow, id, "arbiter", "execute_release", { escrow_id: d }, { expectError: true });
  await sleep(70);
  await step("escrow", "D: after the window anyone executes it (here the arbiter)", escrow, id, "arbiter", "execute_release", { escrow_id: d });
  outcomes.D = await status(d);

  const e = await review("E");
  await step("escrow", "E: buyer approves at once", escrow, id, "buyer", "approve_release", { escrow_id: e });
  outcomes.E = await status(e);

  if (outcomes.A !== "Completed" || outcomes.B !== "Completed" || outcomes.C !== "Refunded" ||
      outcomes.D !== "Completed" || outcomes.E !== "Completed") {
    throw new Error(`escrow: unexpected outcomes ${JSON.stringify(outcomes)}`);
  }
  receipt.contracts.escrow.outcomes = outcomes;
  receipt.contracts.escrow.balances.end = balance(id).toString();
}

// ---------------------------------------------------------------- vesting
if (run("vesting")) {
  const id = section("vesting", deploy("vesting"));
  const amount = 100n * XLM;
  // Creation is the deposit: the funder co-signs and the contract pulls the
  // total from it in the same transaction (needs the funder-pays fix, #822;
  // the v0.2.0 WASM does not pull and fails the balance check below).
  const scheduleId = await step("vesting", "create a 60 s schedule with a 20 s cliff (funder pays 100 XLM in)", vesting, id, "buyer",
    "create_schedule", { funder: addr.deployer, beneficiary: addr.buyer, token: TOKEN, total_amount: amount, cliff: 20n, duration: 60n },
    { cosigners: ["deployer"] });
  receipt.contracts.vesting.balances.after_create = balance(id).toString();
  if (BigInt(receipt.contracts.vesting.balances.after_create) !== amount) {
    throw new Error(`vesting: contract holds ${receipt.contracts.vesting.balances.after_create} after creation, expected ${amount}`);
  }
  const early = await step("vesting", "claim before the cliff pays 0", vesting, id, "buyer", "claim", { schedule_id: scheduleId });
  if (String(early) !== "0") throw new Error(`vesting: claim before the cliff paid ${early}`);
  await sleep(70);
  await step("vesting", "claim after full vesting", vesting, id, "buyer", "claim", { schedule_id: scheduleId });
  receipt.contracts.vesting.balances.end = balance(id).toString();
}

// ------------------------------------------------------- multi-sig wallet
if (run("multi_sig_wallet")) {
  const id = section("multi_sig_wallet", deploy("multi_sig_wallet"));
  await step("multi_sig_wallet", "initialize: 3 owners, threshold 2", multisig, id, "deployer", "initialize",
    { owners: [addr.buyer, addr.seller, addr.arbiter], threshold: 2 });
  await step("multi_sig_wallet", "deposit 100 XLM", multisig, id, "deployer", "deposit",
    { token: TOKEN, from: addr.deployer, amount: 100n * XLM });
  receipt.contracts.multi_sig_wallet.balances.after_deposit = balance(id).toString();
  const tx1 = await step("multi_sig_wallet", "owner submits a 40 XLM withdrawal", multisig, id, "buyer", "submit_withdrawal",
    { submitter: addr.buyer, token: TOKEN, destination: addr.executor, amount: 40n * XLM });
  await step("multi_sig_wallet", "first owner confirms", multisig, id, "buyer", "confirm", { tx_id: tx1, signer: addr.buyer });
  await step("multi_sig_wallet", "execute with 1 of 2 confirmations is refused", multisig, id, "buyer", "execute", { tx_id: tx1 }, { expectError: true });
  await step("multi_sig_wallet", "second owner confirms", multisig, id, "seller", "confirm", { tx_id: tx1, signer: addr.seller });
  await step("multi_sig_wallet", "execute: 40 XLM paid out", multisig, id, "buyer", "execute", { tx_id: tx1 });
  const tx2 = await step("multi_sig_wallet", "owner submits a 60 XLM withdrawal", multisig, id, "arbiter", "submit_withdrawal",
    { submitter: addr.arbiter, token: TOKEN, destination: addr.executor, amount: 60n * XLM });
  await step("multi_sig_wallet", "owner confirms", multisig, id, "arbiter", "confirm", { tx_id: tx2, signer: addr.arbiter });
  await step("multi_sig_wallet", "owner confirms", multisig, id, "seller", "confirm", { tx_id: tx2, signer: addr.seller });
  await step("multi_sig_wallet", "execute: 60 XLM paid out", multisig, id, "arbiter", "execute", { tx_id: tx2 });
  receipt.contracts.multi_sig_wallet.balances.end = balance(id).toString();
}

// ----------------------------------------------------------- DAO governance
if (run("dao_governance")) {
  const id = section("dao_governance", deploy("dao_governance"));
  const bond = 10n * XLM;
  const action = Buffer.from("soroban-forge testnet proof");
  await step("dao_governance", "initialize: XLM balance is voting weight", dao, id, "deployer", "initialize", { governance_token: TOKEN });
  await step("dao_governance", "configure a 10 XLM bond, executor as treasury", dao, id, "deployer", "configure_bond",
    { token: TOKEN, amount: bond, treasury: addr.executor });
  const defeated = await step("dao_governance", "proposal A: propose (bond taken)", dao, id, "buyer", "propose",
    { proposer: addr.buyer, target: id, action, duration: 60n, requires: [], conflicts_with: undefined });
  const passed = await step("dao_governance", "proposal C: propose (bond taken)", dao, id, "arbiter", "propose",
    { proposer: addr.arbiter, target: id, action, duration: 60n, requires: [], conflicts_with: undefined });
  await step("dao_governance", "proposal A: vote against", dao, id, "seller", "vote", { proposal_id: defeated, voter: addr.seller, support: false });
  await step("dao_governance", "proposal C: vote for", dao, id, "seller", "vote", { proposal_id: passed, voter: addr.seller, support: true });
  const cancelled = await step("dao_governance", "proposal B: propose with a 600 s voting delay", dao, id, "seller", "propose_with_delay",
    { proposer: addr.seller, target: id, action, delay: 600n, duration: 60n, requires: [], conflicts_with: undefined });
  receipt.contracts.dao_governance.balances.three_bonds_held = balance(id).toString();
  await step("dao_governance", "proposal B: cancel before voting (bond refunded)", dao, id, "seller", "cancel_proposal",
    { proposal_id: cancelled, proposer: addr.seller });
  await step("dao_governance", "proposal A: finalize before the deadline is refused", dao, id, "buyer", "execute", { proposal_id: defeated }, { expectError: true });
  await sleep(70);
  await step("dao_governance", "proposal A: finalize (defeated, bond forfeited to treasury)", dao, id, "buyer", "execute", { proposal_id: defeated });
  await step("dao_governance", "proposal C: finalize (succeeded)", dao, id, "arbiter", "execute", { proposal_id: passed });
  receipt.contracts.dao_governance.states = {
    A: json((await client(dao, id, "buyer").get_proposal({ proposal_id: defeated })).result.unwrap().state),
    B: json((await client(dao, id, "buyer").get_proposal({ proposal_id: cancelled })).result.unwrap().state),
    C: json((await client(dao, id, "buyer").get_proposal({ proposal_id: passed })).result.unwrap().state),
  };
  receipt.contracts.dao_governance.balances.end = balance(id).toString();
}

// ---------------------------------------------------- subscription payments
if (run("subscription_payments")) {
  const id = section("subscription_payments", deploy("subscription_payments"));
  const subId = await step("subscription_payments", "subscribe: 5 XLM every 30 s", subscription, id, "buyer", "subscribe",
    { subscriber: addr.buyer, provider: addr.seller, token: TOKEN, amount: 5n * XLM, period: 30n });
  await step("subscription_payments", "subscriber prepays 20 XLM", subscription, id, "buyer", "deposit", { subscription_id: subId, amount: 20n * XLM });
  receipt.contracts.subscription_payments.balances.after_prepay = balance(id).toString();
  const early = await step("subscription_payments", "charge before the period ends takes 0", subscription, id, "seller", "charge", { subscription_id: subId });
  if (String(early) !== "0") throw new Error(`subscription: early charge took ${early}`);
  await sleep(35);
  await step("subscription_payments", "provider charges period 1", subscription, id, "seller", "charge", { subscription_id: subId });
  await step("subscription_payments", "subscriber pauses", subscription, id, "buyer", "pause", { subscription_id: subId });
  await step("subscription_payments", "charge while paused is refused", subscription, id, "seller", "charge", { subscription_id: subId }, { expectError: true });
  await step("subscription_payments", "subscriber resumes", subscription, id, "buyer", "resume", { subscription_id: subId });
  await sleep(35);
  await step("subscription_payments", "provider charges period 2", subscription, id, "seller", "charge", { subscription_id: subId });
  await step("subscription_payments", "subscriber cancels (prepaid remainder refunded)", subscription, id, "buyer", "cancel", { subscription_id: subId });

  // Pull mode: no deposit. The provider charges alone (only the seller signs
  // these transactions), spending the allowance the subscriber granted.
  const pullId = await step("subscription_payments", "pull mode: subscribe 2 XLM every 20 s, no deposit", subscription, id, "buyer", "subscribe",
    { subscriber: addr.buyer, provider: addr.seller, token: TOKEN, amount: 2n * XLM, period: 20n });
  await sleep(25);
  const unapproved = await step("subscription_payments", "provider charges with no allowance: nothing moves, past due", subscription, id, "seller", "charge", { subscription_id: pullId });
  const pastDue = unwrap((await client(subscription, id, "buyer").get_subscription({ subscription_id: pullId })).result);
  if (String(unapproved) !== "0" || pastDue.status.tag !== "PastDue") {
    throw new Error(`subscription: unapproved charge took ${unapproved}, status ${pastDue.status.tag}`);
  }
  await approve("subscription_payments", "subscriber approves the contract to pull up to 10 XLM", "buyer", id, 10n * XLM);
  const sellerBefore = balance(addr.seller);
  const pulled = await step("subscription_payments", "provider alone charges the period from the allowance", subscription, id, "seller", "charge", { subscription_id: pullId });
  if (String(pulled) !== String(2n * XLM)) throw new Error(`subscription: pull charge took ${pulled}`);
  receipt.contracts.subscription_payments.pull_mode = {
    // The provider also pays the network fee for its charge transaction.
    provider_balance_change_net_of_fee: (balance(addr.seller) - sellerBefore).toString(),
    status_after_charge: unwrap((await client(subscription, id, "buyer").get_subscription({ subscription_id: pullId })).result).status.tag,
  };
  await step("subscription_payments", "pull mode: subscriber cancels", subscription, id, "buyer", "cancel", { subscription_id: pullId });
  receipt.contracts.subscription_payments.balances.end = balance(id).toString();
}

// ---------------------------------------------------- marketplace royalties
if (run("marketplace_royalties")) {
  const id = section("marketplace_royalties", deploy("marketplace_royalties"));
  const before = { seller: balance(addr.seller), recipient: balance(addr.executor) };
  await step("marketplace_royalties", "collection sets a 5% royalty", marketplace, id, "arbiter", "set_royalty",
    { collection: addr.arbiter, recipient: addr.executor, bps: 500 });
  await step("marketplace_royalties", "settle a 100 XLM sale (payer and collection sign)", marketplace, id, "buyer", "settle_sale",
    { collection: addr.arbiter, token: TOKEN, payer: addr.buyer, seller: addr.seller, amount: 100n * XLM }, { cosigners: ["arbiter"] });
  receipt.contracts.marketplace_royalties.payouts = {
    seller_received: (balance(addr.seller) - before.seller).toString(),
    royalty_recipient_received: (balance(addr.executor) - before.recipient).toString(),
  };
  receipt.contracts.marketplace_royalties.balances.end = balance(id).toString();
}

writeFileSync(opts.receipt, JSON.stringify(receipt, null, 2) + "\n");
console.error(`receipt written to ${opts.receipt}`);
