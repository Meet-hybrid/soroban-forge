# Soroban Forge

[![License](https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![CI](https://github.com/Meet-hybrid/soroban-forge/actions/workflows/ci.yml/badge.svg?branch=develop)](https://github.com/Meet-hybrid/soroban-forge/actions/workflows/ci.yml?query=branch%3Adevelop)
[![Rust](https://img.shields.io/badge/Rust-1.96.0-orange)](rust-toolchain.toml)
[![soroban-sdk](https://img.shields.io/badge/soroban--sdk-29.0.1-654FF0)](Cargo.toml)

**Soroban Forge** is the payment layer for Stellar smart contracts: **escrow,
vesting, subscriptions and royalty settlement** that move real SEP-41 tokens,
plus a DAO with proposal bonds, a multi-sig wallet with withdrawal limits, a
developer CLI and TypeScript bindings.

It works with any SEP-41 token, including tokens built with
[OpenZeppelin Stellar Contracts](https://github.com/OpenZeppelin/stellar-contracts):
use OpenZeppelin for the token and its access control, and Forge for the money
flows on top. That combination has been
[run on testnet](docs/OPENZEPPELIN.md#testnet-proof): escrow, a paused token,
a dispute and vesting, with every token accounted for. See
[Soroban Forge and OpenZeppelin](docs/OPENZEPPELIN.md).

## Proof at a glance

The escrow contract from the **v0.2.0 release is deployed and verified on Stellar
testnet**. Every step below was executed live on 2026-12-07. Check the deployed
bytes yourself with `bash scripts/demo-testnet.sh --verify-deployed` (read-only,
no keys); every transaction is listed in
[docs/testnet/escrow-v0.2.0-receipt.json](docs/testnet/escrow-v0.2.0-receipt.json),
and the [walkthrough](docs/WALKTHROUGH.md) shows each step with expected output.

| Artifact        | Value                                                                                         |
| --------------- | --------------------------------------------------------------------------------------------- |
| Network         | Stellar Testnet (`Test SDF Network ; September 2015`)                                         |
| Escrow contract | `CAMBKWJEDXBSZ4VNA2OLSQ4GTDR7FGMXVAECJKVLI4XQ6JXDOOXHGGC5`                                    |
| WASM sha256     | `b6cf21d16c45271939d2907398e3b26ee1c10ad55ef7968d5d46aac9bf67fc53`                            |
| Built from      | [v0.2.0 release](https://github.com/Meet-hybrid/soroban-forge/releases/tag/v0.2.0) asset · commit `86112ca` · soroban-sdk 29.0.1 · rustc 1.96.0 · 74,769 bytes |
| Deployed        | [upload](https://stellar.expert/explorer/testnet/tx/c58e4688417b1a222d0a996629994c63765e8e1c665ca189bc21c640489ec2bc) · [deploy](https://stellar.expert/explorer/testnet/tx/1611cf873b83acf8bc9a94806ce0468028c18df91e16335d83a9399b7c166149) |
| Token           | native XLM (SAC `CDLZFC3S…CYSC`), 50 XLM per escrow                                            |

| Round | Flow                                                                         | Result                                                                                                                       |
| ----- | ---------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| 1     | create → deposit → release (buyer pays the seller)                           | Completed · [release](https://stellar.expert/explorer/testnet/tx/7caa28bf292b5476980dd5edd86f1d236b446c85334dd89d6eb44a12bad761f0)                                 |
| 2     | create → deposit → dispute (buyer) → arbiter resolves for the seller         | Completed · [resolve](https://stellar.expert/explorer/testnet/tx/adc7764758bc4e80a8587cc1809c35910fd6fc4322fe7b84fbec48ca0a5e2f10)                                 |
| 3     | create → deposit → dispute (seller) → arbiter resolves for the buyer         | Refunded · [resolve](https://stellar.expert/explorer/testnet/tx/0389ac0db71bd0d2b81ec69fc81ea09241d35e9bd299f643b42bb8496f8943bb)                                  |
| 4     | review window: seller requests → execute refused early → anyone executes    | Completed · early execute refused (`DeadlineReached`) · [execute](https://stellar.expert/explorer/testnet/tx/ef1d4f2c0b75e8255611c10fbd2ea9272b2f22e320f43c372dec3962429ceff5) after 60 s |
| 5     | review window: seller requests → buyer approves at once                      | Completed · [approve](https://stellar.expert/explorer/testnet/tx/7126c3f402ceb724ec9de50c9ce1eace434cda237eef0341cbeb549109c73add)                                 |

The contract held 0 before the first round, 50 XLM while each escrow was funded,
and **0 after all five**: everything deposited was paid out or refunded,
matching the in-repo conservation property test. The scripted smoke check
(`scripts/demo-testnet.sh`, live mode) also passed against this deployment with
a test asset: buyer 99,500 + seller 500 = 100,000 minted, contract 0, and the
`escrow_created`, `deposited` and `released` events confirmed in the
transaction receipts.

### The other five contracts on testnet

The remaining v0.2.0 release WASMs are deployed on testnet too, each from the
release asset whose SHA-256 is in the release's `provenance-manifest.json`, and
were run end to end on 2026-12-08 with native XLM through the generated
TypeScript clients. Every transaction is in
[docs/testnet/contracts-v0.2.0-receipt.json](docs/testnet/contracts-v0.2.0-receipt.json);
rerun with [scripts/contracts-testnet-proof.mjs](scripts/contracts-testnet-proof.mjs).
The addresses are in the SDK as `networks.testnet.contracts`.

| Contract | Address | What ran | Contract balance |
| --- | --- | --- | --- |
| Vesting¹ | [`CDGZGADU…S5YD3ZJ`](https://stellar.expert/explorer/testnet/contract/CDGZGADUTF7MZZBD5ST55FVEQBMA3WYLTKPAJL5Z6O5W6JPSJS5YD3ZJ) | Creating the schedule is the deposit: the funder co-signs and 100 XLM moves in the same transaction [tx](https://stellar.expert/explorer/testnet/tx/036bea419a1eb6efb494235023a449c27abb43482049bdf8954dc92a3f58824e); a claim before the 20 s cliff pays 0; after 60 s the beneficiary claims all 100 [tx](https://stellar.expert/explorer/testnet/tx/d3c3eb9671bb1e0e8110e0e608db7ff0fbdfbeafd5308159d0865afaa6d97662) | 0 → 100 → 0 |
| Multi-sig wallet | [`CAS6LBSU…3S7IIO`](https://stellar.expert/explorer/testnet/contract/CAS6LBSU7DTO3FKXCXAI6CTNYJ5DX4NFXRL2WSR76RVWVSD4HD3S7IIO) | 3 owners, threshold 2: executing with 1 confirmation is refused (`#3`); with 2, 40 XLM [tx](https://stellar.expert/explorer/testnet/tx/80579bb519994a819f95a9cd9d6c3dc0c0e819f7990735ee0ff34646e8aaa68c) and then 60 XLM [tx](https://stellar.expert/explorer/testnet/tx/dca923d01a7df711cb79633e10519c825b2ba171facf5220bed32d04f6e9c6b2) are paid out | 100 → 0 |
| DAO governance | [`CCOWENEH…YKHBSO`](https://stellar.expert/explorer/testnet/contract/CCOWENEHEFBZCSQZNADCLY46Q5T6ATYPNFYSBR6C4MWVJE72L5YKHBSO) | 10 XLM bonds: A is voted down and its bond goes to the treasury [tx](https://stellar.expert/explorer/testnet/tx/ff522c2a3e19e089157907d64c881180eb8bc73daae9da223c61d89a443ab16b); B is cancelled before voting and refunded [tx](https://stellar.expert/explorer/testnet/tx/cce19aaf67a5aa75a93d0ce82a3ac08670b94a3520ae1ad6e3e8d3bfcfb2553e); C passes [tx](https://stellar.expert/explorer/testnet/tx/20b45551274a8a1dfea80010cb311471a2dbf185ff233e6689f77cd3e90b3591) | 30 → 10 (C's bond, held until its action runs) |
| Subscription payments² | [`CD3XFBRI…FO2X3B`](https://stellar.expert/explorer/testnet/contract/CD3XFBRIGBMC2A3LECXSUXY5YSCKKWAK2FVQ26IV2GFD7QTHWGFO2X3B) | 20 XLM prepaid; a charge before the period pays 0; two 5 XLM charges [tx](https://stellar.expert/explorer/testnet/tx/0eb2c949f01d5af800a9fa828ad1d21f0eb5b653d72a77ddafee7bb6cf71aa8d); a charge while paused is refused (`#3`); cancel refunds the 10 XLM left [tx](https://stellar.expert/explorer/testnet/tx/6a8675a2a050675506c79f35c116e7caf0b6c8371d19a153f53cc8edc90c5f41). Pull mode, no deposit: the provider's charge with no allowance moves nothing [tx](https://stellar.expert/explorer/testnet/tx/8452a93d14e0040e693b89087dc88c25002fb332d838f0603358b4d85dfb79b7); after the subscriber's `approve` [tx](https://stellar.expert/explorer/testnet/tx/051683f2bff819650658cdc588e30d4bb08c63e8a36335ab1d3c8cff64a7651e), the provider alone charges 2 XLM [tx](https://stellar.expert/explorer/testnet/tx/6a45b0b3c220a9f68c396f0d56e60d29a8b40c40d9c5fe73cf0114feb4f1f57a) | 20 → 0 |
| Marketplace royalties | [`CDEQLFL4…6RMJVB`](https://stellar.expert/explorer/testnet/contract/CDEQLFL4FXN7Z3YERJKBKZEYQERPLU5YXIEXP3DKOIIKCZT4ZK6RMJVB) | 5% royalty; a 100 XLM sale signed by payer and collection pays the seller exactly 95 and the recipient exactly 5 [tx](https://stellar.expert/explorer/testnet/tx/4c6e72170ab8548426fe5dad3c1f6f1042e697f06431af7ad7286fbed02fc54f) | never holds funds |

¹ Vesting is not the v0.2.0 WASM: it is `develop@17f8f9e`, with the
funder-pays fix (#822), proven in
[docs/testnet/vesting-develop-17f8f9e-receipt.json](docs/testnet/vesting-develop-17f8f9e-receipt.json).
The v0.2.0 vesting contract (`CBUEGEOJ…BB4AP4`) lets anyone create an unfunded
schedule and claim other schedules' deposits; do not use it.

² Subscription payments is not the v0.2.0 WASM: it is `develop@779981f`, where
pull-mode charges spend the subscriber's token allowance (#826), proven in
[docs/testnet/subscription-payments-develop-779981f-receipt.json](docs/testnet/subscription-payments-develop-779981f-receipt.json).
In the v0.2.0 contract (`CCOFLDBV…4QDE3U`) a pull-mode charge needs the
subscriber's signature, so a provider cannot bill alone; prepaid works.

DAO proposal C passed but its action was not run: executing a passed proposal
calls `execute(Bytes)` on a target contract, and none of the six contracts is
such a target, so C's bond stays held. Error `#3` is `InvalidInput`.

### Verify the deployed contract

[scripts/demo-testnet.sh](scripts/demo-testnet.sh) fetches the WASM deployed at
the escrow address and checks its SHA-256 against
[docs/testnet/escrow-wasm.sha256](docs/testnet/escrow-wasm.sha256). It needs the
[Stellar CLI](https://developers.stellar.org/docs/tools/cli) and network access,
but no keys or funds, and writes a machine-readable receipt:

```bash
bash scripts/demo-testnet.sh --verify-deployed --receipt artifacts/escrow-smoke-receipt.json
# verified sha256: b6cf21d1…fc53 (74769 bytes)
```

`--dry-run` needs nothing at all, but only prints the planned flow and writes a
template receipt; it verifies nothing.

For a live `create_escrow → deposit → release` check, provide existing Stellar
CLI identities and explicit `ESCROW_ID` and `TOKEN_ID` values (a token other
than XLM, so transaction fees don't affect the balance checks). The live flow
first runs the same deployed-WASM check, then asserts `Completed`, verifies
successful transaction receipts contain the expected lifecycle events, checks
buyer/seller/contract conservation, and records transaction hashes in the JSON
receipt. It never creates, funds, prints, or commits keys. See the
[reviewer walkthrough](docs/WALKTHROUGH.md) for the complete command.

### Reproduce the deployed artifact

The deployed bytes are the `soroban_forge_escrow.wasm` attached to the
[v0.2.0 release](https://github.com/Meet-hybrid/soroban-forge/releases/tag/v0.2.0),
built by `release.yml` from the tagged commit and recorded in the release's
`provenance-manifest.json`:

```bash
gh release download v0.2.0 -R Meet-hybrid/soroban-forge -p soroban_forge_escrow.wasm
sha256sum soroban_forge_escrow.wasm
# b6cf21d16c45271939d2907398e3b26ee1c10ad55ef7968d5d46aac9bf67fc53
```

To rebuild it from source, check out `v0.2.0` and run the same build as the
release workflow (`stellar contract build --locked --profile release --optimize=false`
with stellar-cli 28.0.0 and the pinned rustc 1.96.0). A byte-for-byte rebuild
of this artifact outside CI has not been checked yet.

To compare any local artifact without network access, use the CLI:
`soroban-forge inspect --dry-run --wasm <path> --expected <sha256>`.

The previous proof deployment (`CC227UDF…BZHSB`, built from `34c7f06` with
soroban-sdk 27) is still on testnet and is the one used by the
[OpenZeppelin token proof](docs/OPENZEPPELIN.md); it predates review windows.

> Honest notes: testnet only (no mainnet deployment); the smoke harness uses
> caller-provided CLI identities and never manages private keys; two-auth
> escrow creation was deliberately **rejected as a design** — a live
> `TxBadAuth` on every standard signing path during this demo motivated the
> buyer-only creation flow. See [docs/KNOWN-LIMITATIONS.md](docs/KNOWN-LIMITATIONS.md).

The goal is simple: stop rewriting the same contracts for every project. Pick a
well-documented foundation, audit it for your use case, and ship.

> **Status:** Under active development. The contracts are **not independently
> audited**; do your own security review before production use. All six
> contracts settle real SEP-41 tokens, and **escrow is the flagship**, verified
> by a conservation property test and the live testnet run above. See the
> [Feature Status Matrix](docs/FEATURE-STATUS.md) and
> [Known Limitations](docs/KNOWN-LIMITATIONS.md) for exactly what is and is not
> done.

## Contracts

| Contract                  | Description                                                                                                                                                                                                                                   | Status                                                      |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| **Escrow**                | Three-party escrow for real SEP-41 tokens: `create` → `deposit` → `release_partial` / `release` / `refund` / `dispute` → `resolve` / `cancel`; partial-release accounting, arbiter dispute flow, lifecycle events, persistent storage and TTL | ✅ **Flagship** · conservation property verified |
| **Vesting**               | Time-locked token release with cliff and linear release (`create_schedule → claim / claimable`) — `claim` settles through a real SEP-41 transfer                                                                                              | ✅ Settlement                                    |
| **Multi-Sig Wallet**      | Multi-owner wallet with threshold-gated opaque and typed calls, optional transaction expiry, withdrawals with rolling limits, and owner/threshold governance; transaction records in persistent storage with TTL                              | ✅ State machine                                 |
| **DAO Governance**        | On-chain proposals with weighted voting and deadlines; SEP-41 bonds are pulled at `propose` and refunded or forfeited at terminal transitions; approved actions dispatch on-chain; proposer cooldown limits concurrent proposals              | ✅ **Bond settlement**                           |
| **Subscription Payments** | Recurring billing with provider opt-in (`subscribe` / `subscribe_on_behalf_of` → `charge` / `pause` / `resume` / `cancel`) — `charge` executes a real subscriber → provider SEP-41 transfer with past-due retry and auto-cancel               | ✅ Settlement                                    |
| **Marketplace Royalties** | Configurable royalty splits with real SEP-41 settlement: `settle_sale` pays the seller and recipient, and `settle_sales` atomically batches up to 20 sales                                                                                    | ✅ Settlement                                               |

Implementation work is tracked as scoped, labeled
[issues](https://github.com/Meet-hybrid/soroban-forge/issues).

The Next.js example can be deployed to Vercel directly from this repository;
see the [Vercel deployment guide](docs/VERCEL-DEPLOYMENT.md). The local SDK
is built as part of the deployment, so npm publication is optional.

## Architecture

```mermaid
flowchart LR
    subgraph Contracts["Contract crates"]
        escrow[escrow]
        vesting[vesting]
        multisig[multi-sig-wallet]
        dao[dao-governance]
        subs[subscription-payments]
        royalties[marketplace-royalties]
    end

    shared[shared-utils<br/>errors · types · storage patterns]
    testutils[test-utils<br/>Env harness · mock accounts]
    sdk[soroban-sdk 29.0.1 / macros 27.0.6]
    cli[cli<br/>build · lint · test · deploy · new · verify · invoke · events · inspect · doctor]
    ts[typescript-sdk]
    net[(Stellar network)]

    Contracts --> shared
    Contracts --> testutils
    shared --> sdk
    Contracts --> sdk
    cli --> Contracts
    ts --> Contracts
    Contracts --> net
```

The workspace is a virtual Cargo workspace: each contract is its own crate so
it can be deployed and upgraded independently, while `shared-utils` and
`test-utils` keep error handling, storage patterns, and test harnesses DRY.

### Escrow lifecycle

```mermaid
stateDiagram-v2
    [*] --> Pending: create_escrow
    Pending --> Funded: deposit
    Funded --> Funded: release_partial (partial)
    Funded --> Completed: release_partial (final) / release
    Funded --> Refunded: refund (remaining balance)
    Pending --> Cancelled: cancel
    Funded --> Disputed: dispute (remaining frozen)
    Disputed --> Completed: resolve (seller wins)
    Disputed --> Refunded: resolve (buyer wins)
```

## Repository layout

```
soroban-forge/
├── crates/                   # Rust smart contracts and libraries
│   ├── shared-utils/         # ForgeError, storage patterns, shared types
│   ├── test-utils/           # Soroban Env test harness and mock accounts
│   ├── cli/                  # Developer CLI (see "Use the developer CLI")
│   ├── composition-tests/    # Cross-contract tests
│   ├── escrow/
│   ├── vesting/
│   ├── multi-sig-wallet/
│   ├── dao-governance/
│   ├── subscription-payments/
│   └── marketplace-royalties/
├── packages/                 # Language bindings and example apps
│   ├── typescript-sdk/       # @soroban-forge/escrow-client (generated from the deployed escrow ABI)
│   ├── vesting-client/       # @soroban-forge/vesting-client (generated)
│   ├── multi-sig-wallet-client/  # @soroban-forge/multi-sig-wallet-client (generated)
│   ├── subscription-payments-client/  # @soroban-forge/subscription-payments-client (generated)
│   ├── marketplace-royalties-client/  # @soroban-forge/marketplace-royalties-client (generated)
│   ├── dao-governance-client/  # @soroban-forge/dao-governance-client (generated)
│   ├── nextjs-example/       # Next.js testnet escrow demo (Freighter wallet)
│   └── deployment-templates/ # Docker and deployment templates
├── indexer/                  # Contract event schema and fixtures for indexers
├── docs/                     # Architecture, tutorials, best practices
├── templates/                # Contract scaffolding templates
└── scripts/                  # Testnet verification, client generation, maintainer tooling
```

Tests live inside each contract crate as Soroban `Env`-based test modules and
run through `cargo test --workspace`.

## Quick Start

### 1. Prerequisites

The workspace pins **Rust 1.96.0** in `rust-toolchain.toml` (rustup installs it
and the `wasm32v1-none` target on first use). soroban-sdk 29 contracts must be
built to WASM with the **Stellar CLI v25.2.0 or newer**; plain
`cargo build --target wasm32v1-none` is rejected.

```bash
cargo install --locked stellar-cli       # or see developers.stellar.org/docs/tools/cli
stellar --version                        # 25.2.0 or newer
```

### 2. Clone and verify

```bash
git clone https://github.com/Meet-hybrid/soroban-forge.git
cd soroban-forge

cargo build --workspace --all-targets --locked   # compile everything
cargo test --workspace --all-targets --locked    # run the contract test suite
make lint                                        # fmt + clippy gates
```

### 3. Build a contract to WASM

```bash
stellar contract build --locked --package soroban-forge-escrow
# → target/wasm32v1-none/release/soroban_forge_escrow.wasm
```

### 4. Use the developer CLI

```bash
cargo run -p soroban-forge-cli -- --help
cargo run -p soroban-forge-cli -- build --release
cargo run -p soroban-forge-cli -- test --package soroban-forge-escrow
cargo run -p soroban-forge-cli -- scaffold-validate crates/my-contract
cargo run -p soroban-forge-cli -- doctor        # check your toolchain and environment

# Contract interaction
cargo run -p soroban-forge-cli -- invoke --contract <CONTRACT_ID> --function balance --network testnet
cargo run -p soroban-forge-cli -- events --contract <CONTRACT_ID> --since <LEDGER> --network testnet

# Validate a transaction plan offline (text or --json report)
cargo run -p soroban-forge-cli -- validate-plan --plan crates/cli/fixtures/plans/valid-create-escrow.json --expected-network testnet
# Stream events in JSONL format for machine processing
cargo run -p soroban-forge-cli -- events --contract <CONTRACT_ID> --network testnet --jsonl
# Compare two local WASM contract interfaces
cargo run -p soroban-forge-cli -- compare old.wasm new.wasm --json
# Compare storage-relevant schemas for upgrade/migration risk
cargo run -p soroban-forge-cli -- storage-diff --source old.wasm --target new.wasm --json
# Follow live events, optionally filtering to a decoded topic name
cargo run -p soroban-forge-cli -- events --contract <CONTRACT_ID> --network testnet --stream --topic Transfer
# Emit one decoded event object per line for machine processing
cargo run -p soroban-forge-cli -- events --contract <CONTRACT_ID> --network testnet --format jsonl
```

Commands: `build`, `lint`, `test`, `deploy`, `new`, `scaffold-validate`,
`verify`, `invoke`, `decode-failure`, `events`, `inspect`, `compare`,
`storage-diff` and `doctor`. Run any of them with `--help` for options.

### 5. Deploy to testnet

```bash
stellar contract deploy \
  --wasm target/wasm32v1-none/release/soroban_forge_escrow.wasm \
  --source-account <YOUR_KEYPAIR_NAME> \
  --network testnet
```

Then exercise the deployed contract with `stellar contract invoke` — e.g.
`create_escrow(buyer, seller, arbiter, token, amount, timeout)`, then
`deposit` (moves real tokens), `release`, `refund`, `dispute` + `resolve`,
or `cancel` per the lifecycle above.

## Development

```bash
make build         # cargo build --workspace --all-targets
make test          # cargo test --workspace --all-targets
make format        # cargo fmt --all
make lint          # cargo clippy --workspace --all-targets -- -D warnings
make audit         # cargo audit (requires cargo-audit)
make doc           # open rustdoc
```

### Regenerate the TypeScript clients

The six `packages/*-client` directories are generated bindings produced from
each contract's WASM. Regenerate them all from a clean local build with:

```bash
bash scripts/generate-clients.sh
```

This builds every contract for `wasm32v1-none` and runs the pinned Stellar
CLI's `stellar contract bindings typescript --wasm` for each one, wiping and
rewriting each package directory. Then build the packages:

```bash
(cd packages/typescript-sdk && npm install && npm run build)
(cd packages/nextjs-example && npm install && npm run build)
```

CI (`.github/workflows/ci.yml`) enforces: **Repo Hygiene · Rustfmt · Clippy
(-D warnings) · Build · Test · Security Audit · Dependency Policy · WASM Size
Check · Scaffold Check · TypeScript SDK · Provenance Manifest**, with `--locked`
for reproducible builds and a per-contract WASM size budget.

## Documentation

- [Getting Started](docs/tutorials/getting-started.md)
- [Writing Your First Contract](docs/tutorials/writing-your-first-contract.md)
- [Architecture](docs/architecture/architecture.md)
- [Contract Overview](docs/contracts/index.md)
- [Feature Status Matrix](docs/FEATURE-STATUS.md)
- [Known Limitations](docs/KNOWN-LIMITATIONS.md)
- [Storage Patterns](docs/architecture/storage-patterns.md)
- [Smart Contract Security](docs/best-practices/smart-contract-security.md)
- [Testing Strategy](docs/best-practices/testing-strategy.md)

## Contributing

We welcome contributions! Please read [CONTRIBUTING.md](CONTRIBUTING.md) for
our code of conduct and contribution process. Contributor-facing work is
scoped as labeled [issues](https://github.com/Meet-hybrid/soroban-forge/issues).

Contributions are **fork-first**: fork the repository, work on a branch in your
fork, and open a pull request against **`develop`** (the default branch). Each
issue lists its acceptance criteria and verification commands.

Once a maintainer approves the latest commit and CI is green,
[ForgeGuard](docs/FORGEGUARD.md) squash-merges the pull request automatically.
Approve only when the PR is ready to land, or add the `forgeguard:hold` label.

## Security

Please read [SECURITY.md](SECURITY.md) for how to report vulnerabilities.

## License

Licensed under either of

- [Apache License, Version 2.0](LICENSE-Apache)
- [MIT license](LICENSE-MIT)

at your option.

## Acknowledgments

Built for the Stellar developer community.
