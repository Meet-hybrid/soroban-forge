# DAO Governance Contract

On-chain proposal system with voting, bonded proposal creation, and
permissionless execution of approved opaque actions.

- **Source:** `crates/dao-governance`
- **Client:** `SorobanForgeDaoGovernanceClient` (generated)
- **Related:** [Contract index](./index.md), [Feature Status Matrix](../FEATURE-STATUS.md), [Known Limitations](../KNOWN-LIMITATIONS.md), [Multi-Sig Wallet](./multi-sig-wallet.md)

## Interface

### Governance policy decisions

Use `set_governance_policy(quorum_bps, min_participation, voting_period)` to
choose a complete decision policy. `quorum_bps` is the required for-vote share
of all cast weight, `min_participation` is the minimum combined for and against
weight, and `voting_period` is the proposal window in ledger seconds. A proposal
passes only when participation is met, quorum is met, and for votes strictly
exceed against votes.

#### Small team

- **Policy:** `quorum_bps = 6_000`, `min_participation = 1_000`,
  `voting_period = 10_000` seconds.
- **Pass example:** 20,000 for and 10,000 against. Participation is 30,000,
  the for share is 66.67%, and both thresholds pass.
- **Fail example:** 10,000 for and 15,000 against. Participation is 25,000,
  but the for share is 40%, so it fails majority and quorum.

#### Token community

- **Policy:** `quorum_bps = 7_500`, `min_participation = 2_000`,
  `voting_period = 10_000` seconds.
- **Pass example:** 30,000 for and 0 against. Participation is 30,000 and the
  for share is 100%, so it passes.
- **Fail example:** 20,000 for and 10,000 against. Participation is 30,000,
  but the for share is 66.67%, below the 75% quorum.

#### Cautious treasury

- **Policy:** `quorum_bps = 6_000`, `min_participation = 15_000`,
  `voting_period = 5_000` seconds.
- **Pass example:** 20,000 for and 0 against. Participation is 20,000, at least
  the 15,000 minimum, and the for share is 100%, so it passes.
- **Fail example:** 10,000 for and 10,000 against. Participation is 20,000,
  but the for share is only 50%, below the 60% quorum and below a strict
  majority.

These values are checked by the governance policy tests in
`crates/dao-governance/src/lib.rs`, including exact voting-period boundaries.

```rust
fn initialize(governance_token) -> Result<(), ForgeError>
fn configure_bond(token, amount, treasury) -> Result<(), ForgeError>
fn get_bond_config() -> Result<BondConfig, ForgeError>
fn get_config_summary() -> GovernanceConfigSummary
fn configure_category_rules(rules) -> Result<(), ForgeError>
fn get_category_rules(category) -> Result<CategoryRules, ForgeError>
fn propose(proposer, target, action, duration) -> Result<u64, ForgeError>
fn propose_with_category(proposer, target, action, category) -> Result<u64, ForgeError>
fn vote(proposal_id, voter, support) -> Result<(), ForgeError>
fn revise_vote(proposal_id, voter, support) -> Result<(), ForgeError>
fn execute(proposal_id) -> Result<(), ForgeError>
fn cancel_proposal(proposal_id, proposer) -> Result<(), ForgeError>
fn get_proposal(proposal_id) -> Result<Proposal, ForgeError>
fn get_proposal_count() -> u64
fn get_proposals(offset, limit) -> Result<Vec<Proposal>, ForgeError>
fn get_proposal_ids_by_status(state, offset, limit) -> Result<Vec<u64>, ForgeError>
fn proposals_for_voter(voter, cursor, limit) -> VoterProposalsPage
fn has_voted(proposal_id, voter) -> Result<bool, ForgeError>
fn get_vote_receipt(proposal_id, voter) -> Result<VoteReceipt, ForgeError>
fn get_vote_revision_count(proposal_id, voter) -> Result<u32, ForgeError>
fn get_active_proposal_count(proposer) -> u32
fn touch_ttl(proposal_id) -> Result<(), ForgeError>
fn delegate(from, to) -> Result<(), ForgeError>
fn undelegate(from) -> Result<(), ForgeError>
fn deposit_votes(account, amount) -> Result<i128, ForgeError>
fn withdraw_votes(account, amount) -> Result<i128, ForgeError>
fn get_deposit(account) -> i128
fn get_total_deposits() -> i128
fn get_snapshot_balance(proposal_id, account) -> Result<i128, ForgeError>
fn get_voting_power_at(proposal_id, account) -> Result<i128, ForgeError>
```

`initialize(governance_token)` must configure a SEP-41 token once before
voting; a second call returns `ForgeError::AlreadyInitialized`. `action` is
forwarded as a single `Bytes` argument to the target contract's `execute`
entrypoint. Each voter may vote once, and the voter's creation-time snapshot
weight (see [Snapshot voting and delegation](#snapshot-voting-and-delegation))
is added to the selected tally. A zero-weight vote is
rejected with `ForgeError::InvalidInput`. Finalisation still requires a
strict weighted majority. After the deadline, the first `execute` call finalises the vote; a
succeeded proposal is then dispatched by a subsequent permissionless
`execute` call. Only a successful target invocation changes `Succeeded` to
`action` is forwarded as a single `Bytes` argument to the target contract's
`execute` entrypoint. Voting remains one vote per voter. `propose` is retained
as a Standard-category compatibility shortcut; `propose_with_category` selects
the category's configured voting period. After the deadline, the first
`execute` call finalises the vote; a succeeded proposal is dispatched by a
subsequent permissionless `execute` call once its configured execution delay
has elapsed. Only a successful target invocation changes `Succeeded` to
`Executed`. A target revert returns
`ForgeError::ContractInvocationFailed` and leaves the proposal retryable in
`Succeeded`.

## Proposal categories

Call `configure_category_rules` once during deployment with exactly one
`CategoryRules` record for each category. The configuration is permissionless
and immutable; as with the bond setup, the deployer should configure it in the
deployment transaction before opening the contract to callers. Proposals are
rejected with `ForgeError::NotInitialized` until rules are configured.

Each record contains a voting period in seconds, a minimum number of votes
cast for quorum, an approval threshold in basis points, and an execution delay
in seconds. The electorate is not token-weighted, so quorum counts unique
voters. The approval threshold is checked against all votes cast. For example,
`6_667` requires at least 66.67% of votes to support the proposal.

| Category     | Example period | Example quorum | Example approval | Example delay |
| ------------ | -------------: | -------------: | ---------------: | ------------: |
| `Standard`   |          1 day |              1 |           50.01% |             0 |
| `Financial`  |         2 days |              2 |           66.67% |        1 hour |
| `Governance` |         7 days |              3 |              75% |         1 day |
| `Emergency`  |         1 hour |              1 |           50.01% |             0 |

These are recommended example values, not hard-coded contract defaults. A
proposal becomes `Defeated` if it misses quorum or its approval threshold.
`execute_after` is recorded as `voting_ends + execution_delay`; a premature
dispatch attempt returns `ForgeError::InvalidInput` without changing the
`Succeeded` proposal.

The DAO call itself is permissionless after voting has ended. A target's own
`require_auth` is not implicitly satisfied by the DAO's cross-contract call;
targets that require authorization must receive an authorization path that
the target contract accepts (see [Execute dispatch](#execute-dispatch)).

## State machine

Proposals progress through the following states, driven entirely by
`propose`, `vote`, `execute`, and `cancel_proposal`:

| State       | Meaning                                                                           | Entered from             | Exits to                             |
| ----------- | --------------------------------------------------------------------------------- | ------------------------ | ------------------------------------ |
| `Active`    | Voting in progress                                                                | `propose`                | `Succeeded`, `Defeated`, `Cancelled` |
| `Succeeded` | Quorum and category approval threshold met after the deadline                     | `execute` (finalisation) | `Executed`                           |
| `Defeated`  | Quorum or category approval threshold missed                                      | `execute` (finalisation) | — (terminal)                         |
| `Executed`  | Target dispatch succeeded                                                         | `execute` (dispatch)     | — (terminal)                         |
| `Cancelled` | Withdrawn by the original proposer                                                | `cancel_proposal`        | — (terminal)                         |
| `Queued`    | Reserved for an optional timelock; **not reachable** through the public interface | —                        | —                                    |

```text
propose_with_category (voting_ends = now + category.voting_period)
  --> Active --vote × n--> deadline passes
  --> execute: quorum + approval threshold ? Succeeded : Defeated
  --> wait until execute_after = voting_ends + category.execution_delay
  --> execute (on Succeeded): target.execute(action) --> Executed (terminal)
  --> cancel (proposer only): Cancelled (terminal)
```

Transition rules enforced by the contract:

- `vote` requires the proposal to be `Active` and the deadline not yet
  reached (`ForgeError::DeadlineReached` otherwise). It requires the voter to
  authorize and adds the weight they had locked before the proposal was
  created, plus unspent delegated weight; one vote per voter. Voting before `initialize` returns
  `ForgeError::NotInitialized`.
- `revise_vote` lets a voter who has already cast a vote change its direction
  (for → against, or against → for) while the proposal is still `Active` and
  strictly before `voting_ends`. The originally recorded weight is moved
  between tally sides using checked arithmetic — the token balance is never
  re-read, so token transfers after voting do not affect voting power. Returns
  `ForgeError::InvalidState` if the proposal is not `Active`
  (expired, cancelled, executed, or defeated), `ForgeError::DeadlineReached`
  once the deadline passes, and `ForgeError::InvalidInput` if the voter has
  not cast a vote yet or if the requested direction matches the existing one.
  Each successful revision increments the voter's revision count (readable
  via `get_vote_revision_count`) and emits a `VoteRevised` event. Failed revisions leave all
  state unchanged.
- `execute` before the deadline is `ForgeError::InvalidInput`.
- On `Active` past deadline, `execute` finalises: quorum and the category's
  approval threshold must both be met for `Succeeded` (bond stays in custody);
  otherwise → `Defeated` (bond forfeited to the treasury).
- A `Succeeded` proposal is dispatched by a **second, separate** `execute`
  call, no earlier than `execute_after`; dispatch is described in
  [Execute dispatch](#execute-dispatch).
- `Defeated`, `Executed`, `Cancelled`, and still-`Active` proposals reject
  `execute` with `ForgeError::InvalidInput`.
- `cancel_proposal` requires the original proposer
  (`ForgeError::Unauthorized` otherwise) and an `Active` proposal; it works
  even after the deadline and after quorum is met, as long as the proposal
  has not been executed or cancelled.

## Vote receipts

`get_vote_receipt(proposal_id, voter)` is a read-only view for UIs and audit
trails. It returns the `VoteReceipt` recorded when the vote was cast:

```rust
struct VoteReceipt {
    has_voted: bool,
    support: Option<bool>, // Some(true) = for, Some(false) = against
    weight: i128,          // locked snapshot weight, including delegations
}
```

- A voter with no vote gets `has_voted: false`, `support: None`, `weight: 0`.
- An unknown proposal id returns `ForgeError::NotFound`; a well-formed address
  that has never voted is simply a no-vote receipt. Malformed addresses are
  rejected by the host before the query runs (bad addresses map to
  `ForgeError::InvalidInput` in the shared error registry).
- `Abstain` does not exist in this contract; `vote` accepts only `support: bool`.
- The receipt is immutable: later balance changes or delegation changes never
  alter `weight`. The query performs no writes and does not extend TTLs.

Generated TypeScript client usage:

```ts
import { Client } from "@soroban-forge/dao-governance-client";

const client = new Client({
  rpcUrl,
  networkPassphrase,
  contractId,
});

const receipt = await client.get_vote_receipt({
  proposal_id: 42n,
  voter: "G…",
});
console.log(
  receipt.result?.has_voted,
  receipt.result?.support,
  receipt.result?.weight,
);
```

## Voter proposal history

`proposals_for_voter(voter, cursor, limit)` returns proposal ids in the order
in which the voter first cast a vote, starting at the oldest vote. The
per-voter persistent index is appended only on a successful first vote;
revisions preserve the existing position. Start with `cursor = 0` and use
the returned `next_cursor` to continue until it is absent. The page includes
`ids` and `total`, and requested limits are capped at 100. An unknown voter,
zero limit or cursor past the history returns an empty page. The query
requires no authorization and makes no storage writes.

The index records first votes cast after the feature is installed. Earlier
votes remain accessible as before through `has_voted` and `get_vote_receipt`.

## Open proposal limit per proposer

Governance can limit how many proposals one proposer has open at a time. There is no limit by default.

- **Setting the limit**: `set_max_open_proposals(maximum: Option<u32>)` requires governance authorization. `None` removes the limit. `get_max_open_proposals()` returns the current setting.
- **Enforcement**: Calling `propose` when the proposer is at the limit returns `ForgeError::ProposerCooldown`. A lower limit does not affect proposals that are already open.
- **Accounting**: The open count increments on a successful `propose` and decrements once, when voting is finalized via `execute` (`Succeeded` or `Defeated`) or the proposal is cancelled. A passed proposal that is later executed, expired or vetoed does not decrement it again.
- **Upgrading**: Earlier versions had a fixed limit of 5 and freed the slot on execution. A proposal that had already passed, but not been executed, when a contract was upgraded keeps its slot, so allow for those when setting a limit.
- **Read-only view**: `get_active_proposal_count(proposer: Address) -> u32` returns the current number of open proposals for `proposer` with zero auth requirements and no state mutations.

## Proposal bonds

Every proposal is backed by a bond in a SEP-41 token: paid when the
proposal is created, settled when it reaches a terminal state.

The governance token configured by `initialize` may be the same token as the
proposal bond token or a different token; bond amounts never contribute to
vote weight. Its configuration is stored in instance storage under the
additive `DataKey::GovernanceToken` key. Existing deployments must call
`initialize` once before accepting votes. This addition does not change the
`propose` signature or the serialized `Proposal` shape.

**Configuration.** `configure_bond(token, amount, treasury)` is a one-time,
permissionless write — first caller wins, later calls return
`ForgeError::AlreadyInitialized`, mirroring the multi-sig `initialize`
pattern. The treasury address is fixed here, once, rather than chosen by
the party that later receives forfeited bonds. A non-positive amount is
rejected with `ForgeError::InvalidInput`. While no bond is configured,
`propose` returns `ForgeError::NotInitialized`: free proposals are never
accepted (an unconfigured deployment is unusable, not spam-prone).
**Configuration.** `configure_bond(token, amount, treasury)` and
`configure_category_rules(rules)` are one-time, permissionless writes — first
caller wins, later calls return `ForgeError::AlreadyInitialized`. Configure
both during deployment before opening the contract to callers. The treasury
address is fixed at bond setup; category rules must contain exactly one valid
record for each category. Proposals return `ForgeError::NotInitialized` until
both configurations exist.

**Posting.** `propose` pulls `amount` of `token` from the proposer into
contract custody _before_ any state write, then stores `bond_token`,
`bond_amount`, and `bond_state = Posted` on the proposal and increments the
running custody total (`BondHeld`). A proposer without sufficient balance
fails with `ForgeError::TokenTransferFailed` and no proposal is created.

**Settlement.** Release happens in the same frame as the single terminal
transition — there is no separate refund call, and a bond can only be
released once:

| Transition             | Trigger                                                   | Bond                                               |
| ---------------------- | --------------------------------------------------------- | -------------------------------------------------- |
| `Active → Succeeded`   | quorum and category approval threshold after the deadline | stays in custody (`Posted`)                        |
| `Succeeded → Executed` | successful target dispatch                                | refunded to the proposer (`Refunded`)              |
| `Active → Defeated`    | quorum or category approval threshold missed              | forfeited to the configured treasury (`Forfeited`) |
| `Active → Cancelled`   | proposer revokes the proposal                             | refunded to the proposer (`Refunded`)              |

`BondState` mirrors this exactly: `Posted` (in custody), `Refunded` (back
with the proposer), or `Forfeited` (paid to the treasury).

**Ordering and failure.** Each path validates first (proposal state,
deadline, checked custody arithmetic), then moves the token, then writes
state and emits events — the same transfer-before-state discipline as the
[escrow contract](./escrow.md). A failed transfer reverts the entire
invocation — including a target dispatch that already ran — so the proposal
stays retryable and the custody total never drifts. Token failures are
bucketed as `ForgeError::TokenTransferFailed`; custody arithmetic that would
cross the `i128` boundary surfaces as `ForgeError::ArithmeticOverflow`. The
outgoing transfers need no external signer: contract self-authorization is
implicit in Soroban.

## Execute dispatch

Delivering an approved action is a two-step process, both steps
permissionless and keyed by `execute(proposal_id)`:

1. **Finalisation** (proposal `Active` past the deadline): the tally is
   frozen. Meeting quorum and the category approval threshold moves the proposal to `Succeeded` — the
   bond remains in custody and **no target call is made yet**. Otherwise the
   proposal becomes `Defeated` and the bond is forfeited.
2. **Dispatch** (proposal `Succeeded`): the contract performs a real
   cross-contract call to `proposal.target`'s `execute` entrypoint with the
   stored `action` payload as its sole argument:

   ```rust
   let args = soroban_sdk::vec![&env, proposal.action.into_val(&env)];
   let result = env.try_invoke_contract::<(), ForgeError>(
       &proposal.target,
       &Symbol::new(&env, "execute"),
       args,
   );
   ```

   - **On success:** the bond is refunded to the proposer, the proposal
     transitions to `Executed`, and `Finalised` + `BondReleased` events are
     emitted. The proposal is now terminal.
   - **On target revert:** `ForgeError::ContractInvocationFailed` is
     returned, the proposal **stays `Succeeded`**, the bond stays in
     custody, and the target's state is unchanged — the dispatch can be
     re-attempted by anyone.
   - **On refund failure:** the whole invocation reverts, including the
     already-executed target dispatch; the proposal stays `Succeeded` and
     retryable.

Because the tuple return is `Result<Result<(), ForgeError>, HostError>`, a
host-level abort (e.g. an undeployed target or a missing entrypoint) is
indistinguishable from a typed revert and both are surfaced as
`ForgeError::ContractInvocationFailed`.

**Target contract shape.** Any contract that exposes a public
`fn execute(env: Env, action: Bytes)` entrypoint can be a DAO target — see
`MockTarget`/`RevertingTarget` in the crate's test suite and the
`AuthCheckingTarget` test, which demonstrates that a target's own
`require_auth` is _not_ satisfied by the DAO's call and causes
`ContractInvocationFailed`.

## End-to-end walkthrough

A full lifecycle, from deployment to on-chain effect:

1. **Deploy + configure.** Register `DaoGovernance`, then call
   `initialize(&governance_token)` and
   `configure_bond(&bond_token, &100, &treasury)` once in the deploy
   transaction. Both configurations are immutable; there is no admin role.
   `propose` is rejected until the bond is configured, and `vote` is rejected
   until the governance token is configured.
   `configure_bond(&bond_token, &100, &treasury)` and
   `configure_category_rules(&rules)` in the deploy transaction. Both
   configurations are immutable; there is no admin role. Proposals are
   rejected until both calls complete.

2. **Create a proposal.** A member calls
   `propose_with_category(&proposer, &target, &action_payload, &category)`
   (or the Standard-only `propose` compatibility method). The contract
   transfers 100 units of the bond token from the proposer into custody,
   assigns the next stable `proposal_id`, records the proposal as `Active`
   with category-defined `voting_ends` and `execute_after`, and emits `Proposed` and
   `BondPosted`. The proposer's signature covers the nested bond pull.

3. **Vote.** Each member calls `vote(&proposal_id, &voter, &support)` once.
   Members lock tokens with `deposit_votes` before the proposal is created.
   The contract adds the voter's snapshot weight to `for_votes` or `against_votes`, emits `VoteCast` with that weight,
   and rejects voters with no weight, duplicate votes, votes after the deadline,
   and votes on non-`Active` proposals. A voter may subsequently change
   direction by calling `revise_vote(&proposal_id, &voter, &new_support)`
   before the deadline; the original weight is moved between tally sides and
   a `VoteRevised` event is emitted.

4. **Finalise.** After `voting_ends`, anyone (not just voters — the
   proposal creator or an observer) calls `execute(&proposal_id)`. Meeting
   quorum and the category approval threshold moves the proposal to
   `Succeeded` (`Finalised` event); otherwise it becomes `Defeated` and the bond is forfeited to the
   treasury (`Finalised` + `BondReleased` with `forfeited: true`).

5. **Dispatch.** Anyone calls `execute(&proposal_id)` again. The contract
   invokes `target.execute(action)`. On success it refunds the bond to the
   proposer, marks the proposal `Executed`, and emits `Finalised` +
   `BondReleased` with `forfeited: false`. On failure it stays `Succeeded`
   and can be retried.

6. **Cancel (alternative).** While the proposal is still `Active`, the
   original proposer may call `cancel_proposal(&proposal_id, &proposer)` to
   refund the bond and freeze the proposal as `Cancelled` — even after the
   deadline, as long as it has not been executed.

7. **Keep alive (optional).** A keeper periodically calls
   `touch_ttl(&proposal_id)` to extend the 30-day TTL horizon of long-lived
   proposals (see [Storage & TTL](#storage--ttl-maintenance)).

Indexers reconstruct the full lifecycle from the event stream alone:
`Proposed` → `VoteCast` × n → `Finalised` → (optional `BondReleased`), each
keyed by `proposal_id`.

## Events

The contract emits typed on-chain lifecycle events for indexers and off-chain
monitoring, each keyed by the standard `proposal_id` topic:

- **`Proposed`** — emitted by `propose` once the proposal record and bond
  are in place.
  - Topics: `proposal_id: u64`
  - Data: `data: Proposal` (the full initial record)
- **`VoteCast`** — emitted by `vote` for each accepted vote.
  - Topics: `proposal_id: u64`
  - Data: `voter: Address`, `support: bool`, `weight: i128`
- **`SnapshotRecorded`** — emitted by `propose` after the bond is posted.
  - Topics: `proposal_id: u64`
  - Data: `snapshot_ledger: u32`
- **`VotesDeposited`** / **`VotesWithdrawn`** — emitted by `deposit_votes` /
  `withdraw_votes`.
  - Topics: `account: Address`
  - Data: `amount: i128`, `balance: i128` (the account's new locked balance)
- **`Delegated`** / **`Undelegated`** — emitted by `delegate` / `undelegate`.
  - Topics: `from: Address`
  - Data: `to: Address` (`Delegated` only)
- **`VoteRevised`** — emitted by `revise_vote` for each accepted revision.
  - Topics: `proposal_id: u64`
  - Data: `voter: Address`, `new_support: bool`, `weight: i128`
- **`Finalised`** — emitted by `execute` on every state transition
  (`Active` → `Succeeded`, `Active` → `Defeated`, `Succeeded` → `Executed`).
  - Topics: `proposal_id: u64`
  - Data: `state: ProposalState`, `for_votes: i128`, `against_votes: i128`
- **`BondPosted`** — emitted by `propose` once the bond is in custody.
  - Topics: `proposal_id: u64`
  - Data: `token: Address`, `amount: i128`
- **`BondReleased`** — emitted by `execute` (refund or forfeit) and
  `cancel_proposal` (refund) when a bond leaves custody.
  - Topics: `proposal_id: u64`
  - Data: `token: Address`, `amount: i128`, `to: Address`,
    `forfeited: bool` (`true` = sent to the treasury)

Whenever a bond moves, the bond token's own `transfer` event appears in the
same invocation. Indexers should filter events by the emitting contract
address to separate the DAO's records from the token's.

## Storage & TTL Maintenance

Proposal records (`DataKey::Proposal(u64)`) are stored in persistent storage. So are votes, receipts, abstain totals, revision counts, proposal snapshots and open-proposal counts, each in its own entry, so the number of votes is not limited by the size of the shared instance entry. Records that older versions wrote to instance storage are still read. `DataKey::Count`, `DataKey::Bond` and `DataKey::BondHeld` remain in instance storage.

## Snapshot voting and delegation

Voting weight comes only from governance tokens locked in the DAO contract.
SEP-41 transfers do not notify the DAO, so a record of wallet balances could
count the same tokens for two accounts. Locked tokens cannot move without the
contract seeing it.

**Model**

- `deposit_votes(account, amount)` moves tokens from the account into the
  contract. `withdraw_votes(account, amount)` returns them at any time. Both
  need the account's authorization, and both record a checkpoint of the locked
  balance.
- `propose` records the creation ledger (`get_proposal_snapshot`) and emits
  `SnapshotRecorded`.
- An account's weight on a proposal is its locked balance at the last
  checkpoint taken **strictly before** the creation ledger
  (`get_snapshot_balance`). Later deposits, withdrawals and transfers do not
  change it, so a holder may withdraw after creation and still vote.
- Deposits and bonds may use the same token. They are accounted separately
  (`get_total_deposits` covers deposits only), and a withdrawal can never take
  more than the account locked.
- `delegate(from, to)` / `undelegate(from)` require `from`'s authorization.
  Self-delegation, cycles and chains longer than `MAX_DELEGATION_DEPTH` (8) are
  rejected. A delegator cannot vote directly while delegated. A delegate's
  weight is its own snapshot balance plus the snapshot balances of everyone who
  delegates to it, transitively (`get_voting_power_at`).
- Each account's weight is spent **at most once per proposal**, whether cast
  directly or through a delegate. If a delegate has voted, the delegator
  undelegating afterwards cannot vote that weight again on the same proposal;
  if an account voted directly and then delegates, the delegate does not
  receive that weight. Delegation changes apply to later votes and proposals;
  they never change a recorded receipt or tally.
- `vote_abstain` (and its alias `abstain_vote`) uses the same snapshot weight
  and spends it the same way. Abstain weight counts
  toward participation only.
- Bond custody, dependency checks and execution are unchanged. `revise_vote`
  keeps the weight locked in the receipt.

**Limits**

- Tokens must be locked in an earlier ledger than the proposal. Otherwise the
  account has no weight on it and `vote` fails with `InvalidInput`.
- Each account keeps at most `MAX_CHECKPOINTS` (16) checkpoints and the oldest
  is dropped, so an account that changes its deposit often may lose weight on
  older proposals. It never gains weight.
- `get_voting_power` and the minimum proposer power use the current locked
  balance, not the wallet balance.
- **Upgrading:** nobody has a deposit yet when this version is installed, so
  proposals already open accept no further votes. Let open votes finish first,
  and ask holders to deposit before the next proposal.
- Delegator walks are bounded only by `MAX_DELEGATION_DEPTH`, not by breadth.

`propose`, `vote`, `execute`, and `cancel_proposal` extend proposal persistent storage TTL on every write to a 30-day horizon (`30 * DAY_IN_LEDGERS = 518,400` ledgers).

A permissionless public keeper entrypoint `touch_ttl(proposal_id)` allows anyone to bump a proposal's persistent TTL without modifying its state. If the proposal ID does not exist, `touch_ttl` returns `ForgeError::NotFound`.
