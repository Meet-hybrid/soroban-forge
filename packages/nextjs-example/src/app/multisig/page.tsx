"use client";

import { useCallback, useEffect, useState } from "react";
import { multisig } from "@soroban-forge/escrow-client";
import { contract } from "@stellar/stellar-sdk";
import {
  ActivityLog,
  CONTRACTS,
  EXPLORER,
  WalletCard,
  XLM_SAC,
  clientOptions,
  errorText,
  formatXlm,
  shortAddress,
  useLog,
  useWallet,
  xlmToStroops,
} from "../wallet";
import {
  isAccount,
  isContract,
  parseOwners,
  txActions,
  walletProblem,
  type TxAction,
  type TxStatus,
} from "./logic";

// The multi-sig wallet code already installed on testnet: the v0.2.1 release
// build that the demo wallet runs (docs/testnet/contracts-v0.2.1-receipt.json).
// New wallets are fresh instances of it.
const WASM_HASH = "e73b7999f029f6d4236e3ec93f739074b81ea2acdd3b2dcb793c8f7508251dbf";
const DEMO_WALLET: string = CONTRACTS.multisig;
const RECENT_TXS = 20;
const SAVED_KEY = "soroban-forge:multisig-wallets";

type Tx<T> = { result: { isOk(): boolean; unwrap(): T; unwrapErr(): { message: string } } };

function unwrap<T>(tx: Tx<T>): T {
  if (!tx.result.isOk()) throw new Error(tx.result.unwrapErr().message);
  return tx.result.unwrap();
}

type Sent = {
  sendTransactionResponse?: { hash?: string };
  getTransactionResponse?: { txHash?: string };
};

function txHash(sent: Sent): string {
  return sent.sendTransactionResponse?.hash ?? sent.getTransactionResponse?.txHash ?? "?";
}

function client(contractId: string, account: string | null) {
  return new multisig.Client(clientOptions(contractId, account));
}

type WalletState = {
  id: string;
  owners: string[];
  threshold: number;
  balance: bigint;
  paused: boolean;
  txs: multisig.WalletTx[];
};

async function loadWallet(id: string): Promise<WalletState> {
  const c = client(id, null);
  const [owners, threshold, balance, paused, count] = await Promise.all([
    c.get_owners().then(unwrap),
    c.get_threshold().then(unwrap),
    c.balance({ token: XLM_SAC }).then((tx) => tx.result),
    c.is_paused().then((tx) => tx.result),
    c.get_tx_count().then((tx) => tx.result),
  ]);
  const offset = count > BigInt(RECENT_TXS) ? Number(count) - RECENT_TXS : 0;
  const txs = count === BigInt(0) ? [] : unwrap(await c.get_transactions({ offset, limit: RECENT_TXS }));
  return { id, owners, threshold: Number(threshold), balance, paused, txs: [...txs].reverse() };
}

function readSaved(): string[] {
  try {
    const saved = JSON.parse(localStorage.getItem(SAVED_KEY) ?? "[]");
    return Array.isArray(saved) ? saved.filter((id) => typeof id === "string" && isContract(id)) : [];
  } catch {
    return [];
  }
}

const ACTION_LABEL: Record<TxAction, string> = {
  confirm: "Confirm",
  reject: "Reject",
  cancel: "Cancel",
  execute: "Execute",
};

function describe(kind: multisig.TxKind): string {
  switch (kind.tag) {
    case "Withdrawal": {
      const w = kind.values[0];
      const amount = w.token === XLM_SAC ? formatXlm(w.amount) : `${w.amount} of ${shortAddress(w.token)}`;
      return `Withdraw ${amount} to ${shortAddress(w.destination)}`;
    }
    case "AddOwner":
      return `Add owner ${shortAddress(kind.values[0])}`;
    case "RemoveOwner":
      return `Remove owner ${shortAddress(kind.values[0])}`;
    case "SetThreshold":
      return `Set threshold to ${kind.values[0]}`;
    case "Call":
      return `Call ${kind.values[0].fn_name}`;
    default:
      return kind.tag;
  }
}

export default function MultisigPage() {
  const { log, push } = useLog();
  const wallet = useWallet(push);
  const account = wallet.account;

  const [ownersText, setOwnersText] = useState("");
  const [threshold, setThreshold] = useState("1");
  const [saved, setSaved] = useState<string[]>([]);
  const [lookup, setLookup] = useState(DEMO_WALLET);
  const [state, setState] = useState<WalletState | null>(null);
  const [deposit, setDeposit] = useState("10");
  const [destination, setDestination] = useState("");
  const [amount, setAmount] = useState("1");
  const [busy, setBusy] = useState(false);

  // localStorage only exists in the browser, so read it after hydration.
  useEffect(() => setSaved(readSaved()), []);

  // Start the owner list with the connected wallet, if it is still empty.
  useEffect(() => {
    if (account) setOwnersText((text) => (text.trim() ? text : account));
  }, [account]);

  const open = useCallback(
    async (id: string) => {
      setBusy(true);
      try {
        setState(await loadWallet(id));
        setLookup(id);
      } catch (cause) {
        setState(null);
        push(`Could not read multi-sig wallet ${shortAddress(id)}: ${errorText(cause)}`, true);
      } finally {
        setBusy(false);
      }
    },
    [push],
  );

  useEffect(() => {
    void open(DEMO_WALLET);
  }, [open]);

  async function create() {
    if (!account) return;
    const owners = parseOwners(ownersText);
    const problem = walletProblem(owners, Number(threshold));
    if (problem) {
      push(problem, true);
      return;
    }
    setBusy(true);
    try {
      // Two transactions: deploy a new instance of the installed code, then
      // set its owners. The installed v0.2.1 code has no constructor, unlike
      // the current contract, so deploy it with the generic client and no
      // arguments. The page reads the owners back to confirm it took.
      const { contractId: _unused, ...options } = clientOptions("", account);
      const deployTx = await contract.Client.deploy(null, { ...options, wasmHash: WASM_HASH, format: "hex" });
      const deployed = await deployTx.signAndSend();
      const id = deployed.result.options.contractId;
      push(`Deployed a new multi-sig wallet ${id}. Tx ${txHash(deployed)}`);

      const init = await (await client(id, account).initialize({ owners, threshold: Number(threshold) })).signAndSend();
      unwrap(init);
      push(`Set ${owners.length} owner(s), threshold ${threshold}. Tx ${txHash(init)}`);

      const next = [id, ...saved.filter((s) => s !== id)];
      localStorage.setItem(SAVED_KEY, JSON.stringify(next));
      setSaved(next);
      await open(id);
    } catch (cause) {
      push(`Create failed: ${errorText(cause)}`, true);
    } finally {
      setBusy(false);
    }
  }

  async function run(label: string, send: () => Promise<Sent & Tx<unknown>>) {
    if (!state) return;
    setBusy(true);
    try {
      const sent = await send();
      const value = unwrap(sent);
      push(`${label} confirmed${typeof value === "bigint" ? ` (#${value})` : ""}. Tx ${txHash(sent)}`);
      await open(state.id);
    } catch (cause) {
      push(`${label} failed: ${errorText(cause)}`, true);
    } finally {
      setBusy(false);
    }
  }

  function depositXlm() {
    if (!account || !state) return;
    let stroops: bigint;
    try {
      stroops = xlmToStroops(deposit);
    } catch (cause) {
      push(errorText(cause), true);
      return;
    }
    void run("Deposit", async () =>
      (await client(state.id, account).deposit({ token: XLM_SAC, from: account, amount: stroops })).signAndSend(),
    );
  }

  function submitWithdrawal() {
    if (!account || !state) return;
    if (!isAccount(destination) && !isContract(destination)) {
      push("The destination must be a Stellar address (G… or C…).", true);
      return;
    }
    let stroops: bigint;
    try {
      stroops = xlmToStroops(amount);
    } catch (cause) {
      push(errorText(cause), true);
      return;
    }
    void run("Withdrawal proposal", async () =>
      (
        await client(state.id, account).submit_withdrawal({
          submitter: account,
          token: XLM_SAC,
          destination: destination.trim(),
          amount: stroops,
        })
      ).signAndSend(),
    );
  }

  function act(action: TxAction, txId: bigint) {
    if (!account || !state) return;
    const c = client(state.id, account);
    void run(`${ACTION_LABEL[action]} #${txId}`, async () => {
      switch (action) {
        case "confirm":
          return (await c.confirm({ tx_id: txId, signer: account })).signAndSend();
        case "reject":
          return (await c.reject({ tx_id: txId, signer: account })).signAndSend();
        case "cancel":
          return (await c.cancel_tx({ tx_id: txId, submitter: account })).signAndSend();
        case "execute":
          return (await c.execute({ tx_id: txId })).signAndSend();
      }
    });
  }

  const isOwner = !!account && !!state?.owners.includes(account);

  return (
    <main className="site-container app-page">
      <h1 className="page-title">Multi-sig wallet</h1>
      <p className="page-sub">
        A shared wallet on Stellar testnet: anyone can deposit, but XLM leaves only when enough owners confirm a
        withdrawal. One owner&apos;s rejection stops it. Create your own wallet below, or look at the demo wallet, whose
        owners are the project&apos;s test accounts.
      </p>

      <WalletCard wallet={wallet} />

      <div className="grid gap-6 lg:grid-cols-2">
        <section className="card">
          <h2 className="card-title">Create a wallet</h2>
          <div className="space-y-2">
            <label className="field">
              Owners (one G… address per line)
              <textarea
                value={ownersText}
                onChange={(e) => setOwnersText(e.target.value)}
                rows={4}
                className="input mono"
                placeholder="your address, and the other owners'"
              />
            </label>
            <label className="field">
              Confirmations needed
              <input value={threshold} onChange={(e) => setThreshold(e.target.value)} className="input" />
            </label>
            <span className="hint">
              Creating takes two signatures from you: one to deploy the wallet, one to set its owners.
            </span>
            <button onClick={() => void create()} disabled={!account || busy} className="btn btn-primary btn-block">
              {account ? "Create wallet" : "Connect a wallet to create"}
            </button>
          </div>
        </section>

        <section className="card">
          <h2 className="card-title">Open a wallet</h2>
          <div className="flex gap-2">
            <input
              value={lookup}
              onChange={(e) => setLookup(e.target.value)}
              placeholder="wallet contract id (C…)"
              className="input mono flex-1"
            />
            <button onClick={() => isContract(lookup) && void open(lookup.trim())} disabled={busy} className="btn">
              Open
            </button>
          </div>
          <div className="mt-2 flex flex-wrap items-center gap-2">
            <button onClick={() => void open(DEMO_WALLET)} className="chip">
              Demo wallet
            </button>
            {saved.map((id) => (
              <button key={id} onClick={() => void open(id)} className="chip mono">
                {shortAddress(id)}
              </button>
            ))}
          </div>
          <p className="note">Wallets you create are remembered in this browser. Reading needs no wallet.</p>
        </section>
      </div>

      {state && (
        <section className="card mt-6">
          <div className="flex flex-wrap items-center gap-3">
            <h2 className="card-title" style={{ margin: 0 }}>
              {state.id === DEMO_WALLET ? "Demo wallet" : "Wallet"}
            </h2>
            {state.paused && <span className="badge badge-alert">Paused</span>}
            <button onClick={() => void open(state.id)} disabled={busy} className="btn btn-sm">
              Refresh
            </button>
          </div>
          <p className="note">
            <a className="mono-link break" href={`${EXPLORER}/contract/${state.id}`}>
              {state.id}
            </a>
          </p>

          <dl className="facts mt-4">
            <div>
              <dt>Balance</dt>
              <dd>{formatXlm(state.balance)}</dd>
            </div>
            <div>
              <dt>Confirmations needed</dt>
              <dd>
                {state.threshold} of {state.owners.length}
              </dd>
            </div>
            <div>
              <dt>Owners</dt>
              <dd>
                {state.owners.map((owner) => (
                  <div key={owner}>
                    <a className="mono-link" href={`${EXPLORER}/account/${owner}`} title={owner}>
                      {shortAddress(owner)}
                      {owner === account ? " (you)" : ""}
                    </a>
                  </div>
                ))}
              </dd>
            </div>
          </dl>

          <div className="grid gap-6 lg:grid-cols-2 mt-4">
            <div className="space-y-2">
              <h3>Deposit XLM</h3>
              <div className="flex gap-2">
                <input value={deposit} onChange={(e) => setDeposit(e.target.value)} className="input flex-1" />
                <button onClick={depositXlm} disabled={!account || busy} className="btn">
                  Deposit
                </button>
              </div>
              <p className="note">Anyone can deposit.</p>
            </div>
            <div className="space-y-2">
              <h3>Propose a withdrawal</h3>
              <input
                value={destination}
                onChange={(e) => setDestination(e.target.value)}
                placeholder="send to (G… or C…)"
                className="input mono"
              />
              <div className="flex gap-2">
                <input value={amount} onChange={(e) => setAmount(e.target.value)} className="input flex-1" />
                <button onClick={submitWithdrawal} disabled={!isOwner || busy} className="btn">
                  Propose
                </button>
              </div>
              <p className="note">
                {isOwner
                  ? "Proposing does not count as your confirmation; confirm it below."
                  : "Only owners can propose withdrawals."}
              </p>
            </div>
          </div>

          <h3 className="mt-6">Transactions</h3>
          {state.txs.length === 0 ? (
            <p className="note">No transactions yet.</p>
          ) : (
            <div className="table-wrap">
              <table className="table">
                <thead>
                  <tr>
                    <th>#</th>
                    <th>What</th>
                    <th>Status</th>
                    <th>Confirmed</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {state.txs.map((tx) => {
                    const facts = {
                      submitter: tx.submitter,
                      status: tx.status.tag as TxStatus,
                      confirmations: tx.confirmations,
                      rejections: tx.rejections,
                    };
                    const actions = txActions(facts, account, state.owners, state.threshold);
                    return (
                      <tr key={tx.tx_id.toString()}>
                        <td>{tx.tx_id.toString()}</td>
                        <td>
                          {describe(tx.kind)}
                          <div className="note small">by {shortAddress(tx.submitter)}</div>
                        </td>
                        <td>
                          <span className={tx.status.tag === "Rejected" ? "badge badge-alert" : "badge"}>
                            {tx.status.tag}
                          </span>
                        </td>
                        <td>
                          {tx.confirmations.length} / {state.threshold}
                        </td>
                        <td>
                          <div className="flex flex-wrap gap-2">
                            {actions.map((action) => (
                              <button
                                key={action}
                                onClick={() => act(action, tx.tx_id)}
                                disabled={busy}
                                className={
                                  action === "execute"
                                    ? "btn btn-sm btn-primary"
                                    : action === "reject"
                                      ? "btn btn-sm btn-danger"
                                      : "btn btn-sm"
                                }
                              >
                                {ACTION_LABEL[action]}
                              </button>
                            ))}
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
          {state.txs.length === RECENT_TXS && <p className="note">Showing the latest {RECENT_TXS}.</p>}
        </section>
      )}

      <ActivityLog log={log} />
    </main>
  );
}
