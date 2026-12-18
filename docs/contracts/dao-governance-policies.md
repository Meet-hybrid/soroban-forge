# DAO Governance Policy Examples

`set_governance_policy(quorum_bps, min_participation, voting_period)` lets a
DAO choose how proposals are decided. A proposal snapshots these settings when
it is created. Passing a duration of `0` to `propose` uses the snapshotted
`voting_period`.

The contract succeeds a proposal only when all three checks pass:

- `for_votes > against_votes` (a strict majority)
- `for_votes / (for_votes + against_votes) >= quorum_bps / 10_000`
- `for_votes + against_votes >= min_participation`

Votes are weighted by the voter's governance-token balance when they vote.
`min_participation` is total voting weight cast, not a percentage of all tokens
in circulation. The examples below use equal 10,000-unit votes to make the
arithmetic easy to inspect.

## Small Team

Configure `quorum_bps = 6_000`, `min_participation = 20_000`, and
`voting_period = 172_800` seconds (2 days).

- **Pass:** 20,000 for and 10,000 against. Participation is 30,000, support is
  66.67%, and the proposal has a strict majority.
- **Fail:** 10,000 for and 10,000 against. Participation reaches 20,000, but
  support is only 50% and there is no strict majority.

This policy allows a small electorate to decide promptly while preventing a
tie or a narrow level of support from passing.

## Token Community

Configure `quorum_bps = 6_000`, `min_participation = 30_000`, and
`voting_period = 604_800` seconds (7 days).

- **Pass:** 20,000 for and 10,000 against. Participation reaches 30,000 and
  support is 66.67%, above the 60% threshold.
- **Fail:** 10,000 for and 20,000 against. Participation reaches 30,000, but
  support is only 33.33% and the proposal has no majority.

The higher participation floor and week-long window give a broader electorate
time to take part; the proposal still needs clear support among votes cast.

## Cautious Treasury

Configure `quorum_bps = 7_500`, `min_participation = 30_000`, and
`voting_period = 1_209_600` seconds (14 days).

- **Pass:** 30,000 for and 10,000 against. Participation is 40,000 and support
  is exactly 75%, satisfying both the threshold and strict-majority check.
- **Fail:** 20,000 for and 20,000 against. Participation is 40,000, but
  support is only 50% and the vote is tied.

The longer window and 75% support threshold make treasury proposals harder to
approve without changing the contract's standard finalization process.

The values and outcomes in all three examples are asserted in
`worked_governance_policy_examples_match_documented_outcomes` in the DAO
contract's unit tests.
