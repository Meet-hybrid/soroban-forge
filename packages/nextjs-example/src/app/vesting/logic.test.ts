import test from "node:test";
import assert from "node:assert/strict";

import {
  MAX_DURATION_SECONDS,
  actionsFor,
  createProblem,
  percent,
  toSeconds,
  vestedAt,
  type ScheduleFacts,
} from "./logic.ts";

const FUNDER = "GD4IIK2RGRG34QU5PCLFBS7ZC7UE2MESL2ZP2FARNPLAMQKJ3ALMQIKD";
const BENEFICIARY = "GA4I6SN3YCIH7NX2ZUJVADZPLIUNND6WJVTASLEFRXEHFGUQQRPMEJK5";
const OTHER = "GDL3CW4ZOYLZ6IX63MPWIOZYJHBTXRIPLGVUIK7EWND7IW73UD2O4756";

const base: ScheduleFacts = {
  funder: FUNDER,
  beneficiary: BENEFICIARY,
  pending: null,
  status: "Vesting",
  start: 1_000n,
  cliff: 1_000n,
  duration: 4_000n,
  total: 10_000n,
  claimed: 0n,
  claimable: 0n,
  yours: 0n,
  revokedVested: null,
};

test("vesting ramps linearly from the cliff, as the contract does", () => {
  assert.equal(vestedAt(base, 1_999n), 0n);
  assert.equal(vestedAt(base, 2_000n), 0n);
  assert.equal(vestedAt(base, 3_500n), 5_000n);
  assert.equal(vestedAt(base, 5_000n), 10_000n);
  assert.equal(vestedAt(base, 9_999n), 10_000n);
});

test("cliff equal to duration vests everything at once; revocation freezes", () => {
  assert.equal(vestedAt({ ...base, cliff: 4_000n }, 4_999n), 0n);
  assert.equal(vestedAt({ ...base, cliff: 4_000n }, 5_000n), 10_000n);
  assert.equal(vestedAt({ ...base, revokedVested: 1_234n }, 9_999n), 1_234n);
});

test("durations convert to seconds and reject non-integers", () => {
  assert.equal(toSeconds("5", "minutes"), 300n);
  assert.equal(toSeconds(" 2 ", "days"), 172_800n);
  assert.throws(() => toSeconds("1.5", "hours"));
  assert.throws(() => toSeconds("-1", "seconds"));
});

test("create validation mirrors the contract's rules", () => {
  const ok = { funder: FUNDER, beneficiary: BENEFICIARY, amount: 1n, cliff: 0n, duration: 1n };
  assert.equal(createProblem(ok), null);
  assert.match(createProblem({ ...ok, beneficiary: "nope" }) ?? "", /Stellar account/);
  assert.match(createProblem({ ...ok, beneficiary: FUNDER }) ?? "", /cannot be the funder/);
  assert.match(createProblem({ ...ok, amount: 0n }) ?? "", /more than 0/);
  assert.match(createProblem({ ...ok, duration: 0n }) ?? "", /more than 0/);
  assert.match(createProblem({ ...ok, duration: MAX_DURATION_SECONDS + 1n }) ?? "", /10 years/);
  assert.equal(createProblem({ ...ok, duration: MAX_DURATION_SECONDS }), null);
  assert.match(createProblem({ ...ok, cliff: 2n }) ?? "", /cliff/);
});

test("actions follow the account's role and the schedule's state", () => {
  assert.deepEqual(actionsFor(base, null), []);
  assert.deepEqual(actionsFor(base, OTHER), []);
  assert.deepEqual(actionsFor(base, BENEFICIARY), []);
  assert.deepEqual(actionsFor({ ...base, yours: 1n }, BENEFICIARY), ["claim"]);
  // A former beneficiary still claims what vested before the reassignment.
  assert.deepEqual(actionsFor({ ...base, beneficiary: OTHER, yours: 1n }, BENEFICIARY), ["claim"]);
  assert.deepEqual(actionsFor({ ...base, status: "Revoked", yours: 1n }, BENEFICIARY), ["claim"]);
  assert.deepEqual(actionsFor(base, FUNDER), ["revoke", "propose"]);
  assert.deepEqual(actionsFor({ ...base, status: "Revoked" }, FUNDER), ["refund"]);
  assert.deepEqual(actionsFor({ ...base, status: "Completed" }, FUNDER), []);

  const pending = { ...base, pending: OTHER };
  assert.deepEqual(actionsFor(pending, FUNDER), ["revoke", "cancel"]);
  assert.deepEqual(actionsFor(pending, OTHER), ["accept"]);
  assert.deepEqual(actionsFor({ ...pending, status: "Completed" }, OTHER), []);
});

test("percent handles zero totals", () => {
  assert.equal(percent(5_000n, 10_000n), 50);
  assert.equal(percent(1n, 3n), 33.33);
  assert.equal(percent(1n, 0n), 0);
});
