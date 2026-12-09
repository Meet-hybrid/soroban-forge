import Link from "next/link";

const REPO = "https://github.com/Meet-hybrid/soroban-forge";
const EXPLORER = "https://stellar.expert/explorer/testnet";
const ESCROW_ID = "CAMBKWJEDXBSZ4VNA2OLSQ4GTDR7FGMXVAECJKVLI4XQ6JXDOOXHGGC5";
const WASM_SHA = "b6cf21d16c45271939d2907398e3b26ee1c10ad55ef7968d5d46aac9bf67fc53";

const contracts = [
  {
    name: "Escrow",
    crate: "escrow",
    text: "Three-party escrow for SEP-41 tokens: deposit, partial or full release, refunds, disputes settled by an arbiter, and an optional review window before release.",
  },
  {
    name: "Vesting",
    crate: "vesting",
    text: "Token schedules with a cliff and linear release. Claims settle through a real SEP-41 transfer.",
  },
  {
    name: "Subscription payments",
    crate: "subscription-payments",
    text: "Recurring billing with provider opt-in, pause and resume, past-due retry and automatic cancellation.",
  },
  {
    name: "Marketplace royalties",
    crate: "marketplace-royalties",
    text: "Royalty splits in basis points. A sale pays the seller and every recipient; up to 20 sales settle in one atomic batch.",
  },
  {
    name: "DAO governance",
    crate: "dao-governance",
    text: "Weighted proposals with deadlines. Proposal bonds are taken in tokens and refunded or forfeited at settlement.",
  },
  {
    name: "Multi-sig wallet",
    crate: "multi-sig-wallet",
    text: "Threshold-approved calls and withdrawals with rolling limits, optional expiry and owner governance.",
  },
];

const rounds = [
  ["1", "Buyer deposits and releases to the seller", "Paid to seller", "7caa28bf292b5476980dd5edd86f1d236b446c85334dd89d6eb44a12bad761f0"],
  ["2", "Buyer disputes, arbiter rules for the seller", "Paid to seller", "adc7764758bc4e80a8587cc1809c35910fd6fc4322fe7b84fbec48ca0a5e2f10"],
  ["3", "Seller disputes, arbiter rules for the buyer", "Refunded", "0389ac0db71bd0d2b81ec69fc81ea09241d35e9bd299f643b42bb8496f8943bb"],
  ["4", "Seller requests release; early execution is refused; executed after the window", "Paid to seller", "ef1d4f2c0b75e8255611c10fbd2ea9272b2f22e320f43c372dec3962429ceff5"],
  ["5", "Seller requests release; buyer approves at once", "Paid to seller", "7126c3f402ceb724ec9de50c9ce1eace434cda237eef0341cbeb549109c73add"],
];

// Deployed on testnet and run end to end, see the receipts. All v0.2.0 release
// WASMs except vesting, which is develop@17f8f9e (the funder-pays fix, #822),
// and subscription payments, which is develop@779981f (pull-mode allowance, #826).
const deployments = [
  ["Escrow", "CAMBKWJEDXBSZ4VNA2OLSQ4GTDR7FGMXVAECJKVLI4XQ6JXDOOXHGGC5", "Five escrows: release, both dispute outcomes, review window", "escrow-v0.2.0-receipt.json"],
  ["Vesting", "CDGZGADUTF7MZZBD5ST55FVEQBMA3WYLTKPAJL5Z6O5W6JPSJS5YD3ZJ", "Funded by its creation, 0 claimable before the cliff, fully claimed after", "vesting-develop-17f8f9e-receipt.json"],
  ["Multi-sig wallet", "CAS6LBSU7DTO3FKXCXAI6CTNYJ5DX4NFXRL2WSR76RVWVSD4HD3S7IIO", "Payout refused at 1 of 2 confirmations, paid at 2", "contracts-v0.2.0-receipt.json"],
  ["DAO governance", "CCOWENEHEFBZCSQZNADCLY46Q5T6ATYPNFYSBR6C4MWVJE72L5YKHBSO", "Bonds forfeited, refunded and held by outcome", "contracts-v0.2.0-receipt.json"],
  ["Subscription payments", "CD3XFBRIGBMC2A3LECXSUXY5YSCKKWAK2FVQ26IV2GFD7QTHWGFO2X3B", "Prepaid: charged twice, paused, cancelled with refund. Pull: the provider charges alone from an allowance", "subscription-payments-develop-779981f-receipt.json"],
  ["Marketplace royalties", "CDEQLFL4FXN7Z3YERJKBKZEYQERPLU5YXIEXP3DKOIIKCZT4ZK6RMJVB", "A 100 XLM sale paid 95 to the seller and 5 in royalty", "contracts-v0.2.0-receipt.json"],
];

function short(value: string) {
  return `${value.slice(0, 8)}…${value.slice(-6)}`;
}

export default function Home() {
  return (
    <main>
      <section className="site-container home-intro">
        <p className="home-meta">v0.2.0 · soroban-sdk 29.0.1 · Stellar testnet</p>
        <h1>Payment contracts for Stellar, tested and ready to deploy.</h1>
        <p className="home-lead">
          Soroban Forge is a set of contracts for moving SEP-41 tokens: escrow, vesting,
          subscriptions and royalty settlement, plus a DAO with proposal bonds and a
          multi-sig wallet. It ships with a command-line tool and TypeScript clients.
        </p>
        <div className="home-actions">
          <Link href="/escrow" className="btn btn-primary">
            Try the escrow demo
          </Link>
          <a href={REPO} className="btn">
            View the source
          </a>
        </div>
        <pre className="code-block">
          <code>{`git clone ${REPO}.git
cd soroban-forge
cargo test --workspace --locked`}</code>
        </pre>
      </section>

      <section id="contracts" className="site-container home-section">
        <div className="section-head">
          <h2>Contracts</h2>
          <p>Six contracts in one Rust workspace. Each one moves real tokens and ships with its own tests.</p>
        </div>
        <ul className="contract-list">
          {contracts.map((c) => (
            <li key={c.crate}>
              <div>
                <h3>{c.name}</h3>
                <p>{c.text}</p>
              </div>
              <a href={`${REPO}/tree/develop/crates/${c.crate}`} className="mono-link">
                crates/{c.crate}
              </a>
            </li>
          ))}
        </ul>
      </section>

      <section id="proof" className="site-container home-section">
        <div className="section-head">
          <h2>Testnet proof</h2>
          <p>
            All six contracts from the v0.2.0 release are deployed on Stellar testnet and were
            run end to end with real token transfers. Each contract ended holding exactly what
            it should.
          </p>
        </div>
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>Contract</th>
                <th>Address</th>
                <th>What ran</th>
                <th>Receipt</th>
              </tr>
            </thead>
            <tbody>
              {deployments.map(([name, id, what, receipt]) => (
                <tr key={id}>
                  <td>{name}</td>
                  <td>
                    <a href={`${EXPLORER}/contract/${id}`} className="mono-link">
                      {short(id)}
                    </a>
                  </td>
                  <td>{what}</td>
                  <td>
                    <a href={`${REPO}/blob/develop/docs/testnet/${receipt}`}>JSON</a>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <h3 className="proof-subhead">Escrow in detail</h3>
        <p className="note">
          Five escrows run on 7 December 2026. The contract held nothing before the first and
          nothing after the last: every deposit was paid out or refunded.
        </p>
        <dl className="facts">
          <div>
            <dt>Contract</dt>
            <dd>
              <a href={`${EXPLORER}/contract/${ESCROW_ID}`} className="mono-link break">
                {ESCROW_ID}
              </a>
            </dd>
          </div>
          <div>
            <dt>WASM SHA-256</dt>
            <dd className="mono break">{WASM_SHA}</dd>
          </div>
          <div>
            <dt>Build</dt>
            <dd>
              <a href={`${REPO}/releases/tag/v0.2.0`}>v0.2.0 release</a> · rustc 1.96.0 · 74,769 bytes
            </dd>
          </div>
        </dl>
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>#</th>
                <th>Flow</th>
                <th>Outcome</th>
                <th>Transaction</th>
              </tr>
            </thead>
            <tbody>
              {rounds.map(([n, flow, outcome, tx]) => (
                <tr key={n}>
                  <td>{n}</td>
                  <td>{flow}</td>
                  <td>{outcome}</td>
                  <td>
                    <a href={`${EXPLORER}/tx/${tx}`} className="mono-link">
                      {short(tx)}
                    </a>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <p className="note">
          Check the deployed bytes yourself with <code>bash scripts/demo-testnet.sh --verify-deployed</code>.
          The full list of transactions is in{" "}
          <a href={`${REPO}/blob/develop/docs/testnet/escrow-v0.2.0-receipt.json`}>the receipt</a>.
        </p>
      </section>

      <section className="site-container home-section">
        <div className="section-head">
          <h2>Tooling</h2>
        </div>
        <div className="tool-grid">
          <div>
            <h3>Command-line tool</h3>
            <p>Build, test, validate scaffolds and audit storage lifetimes on a live network.</p>
            <pre className="code-block">
              <code>{`cargo run -p soroban-forge-cli -- doctor
cargo run -p soroban-forge-cli -- ttl-audit \\
  --contract <CONTRACT_ID> --network testnet`}</code>
            </pre>
          </div>
          <div>
            <h3>TypeScript clients</h3>
            <p>Generated, typed clients for every contract, with contract errors mapped to names.</p>
            <pre className="code-block">
              <code>{`import { escrow, networks } from "@soroban-forge/escrow-client";

const client = new escrow.Client({
  ...networks.testnet, rpcUrl, publicKey, signTransaction,
});
const tx = await client.release({ escrow_id: 1n });
await tx.signAndSend();`}</code>
            </pre>
          </div>
        </div>
      </section>
    </main>
  );
}
