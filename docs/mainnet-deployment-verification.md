# Mainnet deployment verification

How to run [`scripts/deploy-mainnet.sh`](../scripts/deploy-mainnet.sh) and check
what it did. The script deploys the **escrow** contract only, with a
zero-value `smoke` asset, and runs three rounds against it.

No mainnet deployment has been recorded for this project yet (see the
[README](../README.md#proof-at-a-glance)). Treat this as the procedure for
making and verifying one, not as evidence that one exists.

Every command below costs real XLM unless it is marked read-only. Run from the
repository root.

```bash
export RPC_URL="${RPC_URL:-https://soroban-rpc.mainnet.stellar.gateway.fm}"
export PASSPHRASE="Public Global Stellar Network ; September 2015"
```

## 1. Funding

The script does not create or fund accounts. It needs three CLI identities:

| Alias            | Role                                            | Fund with |
| ---------------- | ----------------------------------------------- | --------- |
| `sf-main-issuer` | token issuer, deployer (pays rent) and arbiter  | 2.5 XLM   |
| `sf-main-buyer`  | buyer                                           | 2.0 XLM   |
| `sf-main-seller` | seller                                          | 2.0 XLM   |

```bash
stellar keys generate sf-main-issuer
stellar keys generate sf-main-buyer
stellar keys generate sf-main-seller
stellar keys address sf-main-issuer   # send XLM to each printed address
```

If the escrow deploy fails on rent, add 1–2 XLM to the issuer.

## 2. Preflight

The script's balance check is best-effort: it rounds down to whole XLM,
requires at least 2 XLM for each identity (less than the 2.5 XLM the issuer
needs), and carries on if it cannot read a balance. Check the balances yourself
(read-only):

```bash
for name in sf-main-issuer sf-main-buyer sf-main-seller; do
  echo "$name"
  curl -s "https://horizon.stellar.org/accounts/$(stellar keys address "$name")" |
    grep -B1 '"asset_type": "native"'
done
```

- [ ] `stellar --version` is 30 or newer
- [ ] All three identities exist and are funded
- [ ] `git status` is clean and you have noted `git rev-parse HEAD`

## 3. Choose and check the WASM

The script deploys whatever `soroban_forge_escrow.wasm` it finds under
`target/`, which may be a stale build. Put the file you intend to deploy at the
path it looks for first.

To deploy a release asset (recommended, v0.2.1 shown):

```bash
mkdir -p target/wasm32v1-none/release
gh release download v0.2.1 --repo Meet-hybrid/soroban-forge \
  --pattern soroban_forge_escrow.wasm --pattern provenance-manifest.json \
  --dir target/wasm32v1-none/release --clobber
```

To build from your checkout instead, run `scripts/provenance.sh build`, which
also writes `provenance-manifest.json`. Do not rely on the script's fallback
`cargo build`: soroban-sdk rejects a plain `cargo build` for this target.

Cross-check the hash (read-only):

```bash
sha256sum target/wasm32v1-none/release/soroban_forge_escrow.wasm
grep soroban_forge_escrow target/wasm32v1-none/release/provenance-manifest.json
# for a local build the manifest is ./provenance-manifest.json
```

- [ ] The two SHA-256 values match

## 4. Deploy, with the cost gate

```bash
bash scripts/deploy-mainnet.sh 2>&1 | tee mainnet-deploy.log
```

The script prints the network, asset, identities and number of rounds, then
waits for you to type `yes`. Anything else aborts before any deployment or
transaction. It does not print an XLM total. `--yes` skips the gate; do not use
it for a first run.

The three rounds are:

1. create → deposit → release
2. create → deposit → dispute (buyer) → resolve for the seller
3. create → deposit → dispute (seller) → resolve for the buyer

- [ ] The printed `wasm sha256` equals the one from step 3
- [ ] You saved the token ID, escrow ID and escrow numbers

## 5. Verify

All read-only. Set the IDs printed by the script:

```bash
export ESCROW_ID=C...
export TOKEN_ID=C...
NET_ARGS=(--rpc-url "$RPC_URL" --network-passphrase "$PASSPHRASE")
```

The deployed code matches the file you checked:

```bash
stellar contract fetch --id "$ESCROW_ID" "${NET_ARGS[@]}" --out-file deployed.wasm
sha256sum deployed.wasm
```

Each escrow reached its end state (replace `1` with each printed number):

```bash
stellar contract invoke --id "$ESCROW_ID" --source-account sf-main-buyer \
  "${NET_ARGS[@]}" --send=no -- get_escrow --escrow_id 1
```

The contract holds none of the smoke token, and buyer plus seller hold all of
what was minted:

```bash
for account in "$ESCROW_ID" "$(stellar keys address sf-main-buyer)" \
  "$(stellar keys address sf-main-seller)"; do
  stellar token balance --id "$TOKEN_ID" --account "$account" "${NET_ARGS[@]}"
done
```

- [ ] `deployed.wasm` has the expected SHA-256
- [ ] All three escrows are settled
- [ ] The contract balance is 0

## 6. Capture receipts

The script prints an explorer link for the escrow contract, but **not** the
transaction hashes of the deployment or the rounds. Collect them from Horizon
(read-only) before you lose track of which run they belong to:

```bash
for name in sf-main-issuer sf-main-buyer sf-main-seller; do
  echo "$name"
  curl -s "https://horizon.stellar.org/accounts/$(stellar keys address "$name")/transactions?order=desc&limit=20" |
    grep -E '"(hash|created_at)"'
done
```

Open each as `https://stellar.exploreex.com/tx/<hash>` and confirm it succeeded.

## 7. Retry and rollback

The script stops at the first failing command, often without a message because
CLI errors are discarded. Check the last step printed in `mainnet-deploy.log`.

**Retry** by passing the IDs you already have, so nothing is deployed twice:

```bash
# token only was deployed
TOKEN_ID=C... bash scripts/deploy-mainnet.sh
# token and escrow were deployed
TOKEN_ID=C... ESCROW_ID=C... bash scripts/deploy-mainnet.sh
```

Set `TOKEN_ID` whenever the token already exists: deploying the same asset
contract again fails. It can be looked up with
`stellar contract id asset --asset "smoke:$(stellar keys address sf-main-issuer)" "${NET_ARGS[@]}"`.

A retry runs all three rounds again and tries to mint more smoke units, so
compare balances against everything minted across runs.

**Rollback:** a deployed contract cannot be removed. If a deployment is wrong,
do not publish its ID, and deploy a fresh escrow by leaving `ESCROW_ID` unset.
An escrow left `Funded` by a failed run can be closed by having the buyer or
seller call `dispute`, then the arbiter (`sf-main-issuer`) call `resolve`, as in
rounds 2 and 3.

## 8. Record the proof

Add a mainnet table to the README in the same shape as the testnet one:

| Artifact        | Value                                                   |
| --------------- | ------------------------------------------------------- |
| Network         | Stellar Mainnet (`Public Global Stellar Network ; September 2015`) |
| Escrow contract | `<ESCROW_ID>`                                           |
| WASM sha256     | `<hash of deployed.wasm>`                               |
| Built from      | `<release or commit>` · soroban-sdk · rustc · size      |
| Deployed        | `<deploy transaction link>`                             |
| Token           | `smoke` test asset (no monetary value), `<TOKEN_ID>`    |

| Round | Flow                                       | Result                      |
| ----- | ------------------------------------------ | --------------------------- |
| 1     | create → deposit → release                 | Completed · `<tx link>`     |
| 2     | create → deposit → dispute → seller wins   | Completed · `<tx link>`     |
| 3     | create → deposit → dispute → buyer wins    | Refunded · `<tx link>`      |

Do not commit `mainnet-deploy.log` or `deployed.wasm`, and never paste a secret
key into either the table or an issue.
