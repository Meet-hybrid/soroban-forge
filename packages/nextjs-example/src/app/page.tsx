import Link from "next/link";

const REPO = "https://github.com/Meet-hybrid/soroban-forge";
const EXPLORER = "https://stellar.expert/explorer/testnet";
const ESCROW_ID = "CBYCNDVIYDPVJ4BH24NCUISNOBVBVB4FQWAYSN6MXYP35BRR43APNAIS";
const WASM_SHA = "d532340f0ddaeb0faaafbdab3913a48a7715ffd2bcff8b36b739195f6da401a4";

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
  ["1", "Buyer deposits and releases to the seller", "Paid to seller", "7e1f466d5b0bb6d756203563fb87fe6fbebef45b1e56ec7d63f7d461c39f8b36"],
  ["2", "Buyer disputes, arbiter rules for the seller", "Paid to seller", "1f83e19643f63d006ec7a1178056cd4eae483c7b2e792b98aaf12fd788ce9eb2"],
  ["3", "Seller disputes, arbiter rules for the buyer", "Refunded", "313808efb28f0eac9eee7ae19f6d6c627591802665b247109888bc9f9e27fe17"],
  ["4", "Seller requests release; early execution is refused; executed after the window", "Paid to seller", "b5ab2e5abf8eeaacbd3dd677a2dce93641777c59220d919d23f038fbf1659399"],
  ["5", "Seller requests release; buyer approves at once", "Paid to seller", "d1f7575a3f06f3b96b7c439ac93652739ebb47d86212ec3720dcfee091f7beeb"],
];

// The v0.2.1 release WASMs, deployed on testnet and run end to end in one
// proof (docs/testnet/contracts-v0.2.1-receipt.json).
const deployments = [
  ["Escrow", "CBYCNDVIYDPVJ4BH24NCUISNOBVBVB4FQWAYSN6MXYP35BRR43APNAIS", "Five escrows: release, both dispute outcomes, review window", "contracts-v0.2.1-receipt.json"],
  ["Vesting", "CD6WITI5QWDSD5Y35JVEQHARJUQMZJHSLHQTFKAZC4RQZ62YZMEO5WH4", "Funded by its creation, 0 claimable before the cliff, fully claimed after", "contracts-v0.2.1-receipt.json"],
  ["Multi-sig wallet", "CAKJPYC3GBPWN5PS52PJSJP7CBWJ2ERRULW2ZOSTZX5KMKKU7ZYHIOV2", "Payout refused at 1 of 2 confirmations, paid at 2", "contracts-v0.2.1-receipt.json"],
  ["DAO governance", "CB2CERPP2KVDRJWVUATATMEXDX4QSGYCQFE7WVZDMNWCI6UK4B2H37N7", "Bonds forfeited, refunded and held by outcome", "contracts-v0.2.1-receipt.json"],
  ["Subscription payments", "CDA5VN3WTDNZRMWX25SF6TD34IO6GJ7PSGFPFJC5U6AKUNTL56YSVWZQ", "Prepaid: charged twice, paused, cancelled with refund. Pull: the provider charges alone from an allowance", "contracts-v0.2.1-receipt.json"],
  ["Marketplace royalties", "CDESTXLKT5FCNHCFBMFKYT6DB4TBDOLLGCTDFBXDTQXPXIEEWEXIY3HS", "A 100 XLM sale paid 95 to the seller and 5 in royalty", "contracts-v0.2.1-receipt.json"],
];

function short(value: string) {
  return `${value.slice(0, 8)}…${value.slice(-6)}`;
}

export default function Home() {
  return (
    <main>
      <section className="site-container home-intro">
        <p className="home-meta">v0.2.1 · soroban-sdk 29.0.1 · Stellar testnet</p>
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
            All six contracts from the v0.2.1 release are deployed on Stellar testnet and were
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
          Five escrows of 5 XLM run on 9 December 2026. The contract held nothing before the first and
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
              <a href={`${REPO}/releases/tag/v0.2.1`}>v0.2.1 release</a> · rustc 1.96.0 · 74,769 bytes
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
          <a href={`${REPO}/blob/develop/docs/testnet/contracts-v0.2.1-receipt.json`}>the receipt</a>.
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
