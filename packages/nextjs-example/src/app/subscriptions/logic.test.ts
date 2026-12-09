import test from "node:test";
import assert from "node:assert/strict";

import { actionsFor, capProblem, createProblem, describePeriod, nextDue, type SubscriptionFacts } from "./logic.ts";

const SUBSCRIBER = "GA4I6SN3YCIH7NX2ZUJVADZPLIUNND6WJVTASLEFRXEHFGUQQRPMEJK5";
const PROVIDER = "GDL3CW4ZOYLZ6IX63MPWIOZYJHBTXRIPLGVUIK7EWND7IW73UD2O4756";
const OTHER = "GD4IIK2RGRG34QU5PCLFBS7ZC7UE2MESL2ZP2FARNPLAMQKJ3ALMQIKD";

const base: SubscriptionFacts = {
  subscriber: SUBSCRIBER,
  provider: PROVIDER,
  status: "Active",
  amount: 10n,
  period: 60n,
  lastCharged: 1_000n,
  prepaid: 30n,
};

test("create rules", () => {
  const ok = { provider: PROVIDER, amount: 10n, period: 60n, mode: "prepaid" as const, upfront: 30n };
  assert.equal(createProblem(ok), null);
  assert.equal(createProblem({ ...ok, upfront: 10n }), null);
  assert.match(createProblem({ ...ok, provider: "nope" }) ?? "", /provider/);
  assert.match(createProblem({ ...ok, amount: 0n }) ?? "", /amount/);
  assert.match(createProblem({ ...ok, period: 0n }) ?? "", /period/);
  assert.match(createProblem({ ...ok, upfront: 0n }) ?? "", /Prepay/);
  assert.match(createProblem({ ...ok, upfront: 9n }) ?? "", /Prepay/);
  const pull = { ...ok, mode: "pull" as const };
  assert.equal(createProblem({ ...pull, upfront: 10n }), null);
  assert.match(createProblem({ ...pull, upfront: 9n }) ?? "", /spending cap/);
});

test("the next charge is due one period after the last", () => {
  assert.equal(nextDue(base), 1_060n);
});

test("provider charges only once the period has passed", () => {
  assert.deepEqual(actionsFor(base, PROVIDER, 1_059n), ["providerCancel"]);
  assert.deepEqual(actionsFor(base, PROVIDER, 1_060n), ["charge", "providerCancel"]);
  assert.deepEqual(actionsFor({ ...base, status: "PastDue" }, PROVIDER, 1_060n), ["charge", "providerCancel"]);
  assert.deepEqual(actionsFor({ ...base, status: "Paused" }, PROVIDER, 9_999n), ["providerCancel"]);
});

test("subscriber actions follow the status and the balance", () => {
  assert.deepEqual(actionsFor(base, SUBSCRIBER, 0n), ["deposit", "withdraw", "pause", "cancel"]);
  assert.deepEqual(actionsFor({ ...base, prepaid: 0n }, SUBSCRIBER, 0n), ["deposit", "pause", "cancel"]);
  assert.deepEqual(actionsFor({ ...base, status: "Paused" }, SUBSCRIBER, 0n), ["deposit", "withdraw", "resume", "cancel"]);
  assert.deepEqual(actionsFor({ ...base, status: "Cancelled" }, SUBSCRIBER, 0n), []);
  assert.deepEqual(actionsFor(base, OTHER, 9_999n), []);
  assert.deepEqual(actionsFor(base, null, 9_999n), []);
});

test("an account subscribed to itself gets both sides", () => {
  const self = { ...base, provider: SUBSCRIBER };
  assert.deepEqual(actionsFor(self, SUBSCRIBER, 1_060n), ["charge", "deposit", "withdraw", "pause", "cancel"]);
});

test("periods read in the largest whole unit", () => {
  assert.equal(describePeriod(30n), "30 seconds");
  assert.equal(describePeriod(1n), "1 second");
  assert.equal(describePeriod(120n), "2 minutes");
  assert.equal(describePeriod(90n), "90 seconds");
  assert.equal(describePeriod(86_400n), "1 day");
  assert.equal(describePeriod(7_200n), "2 hours");
});

test("pull mode: the subscriber manages a spending cap instead of a balance", () => {
  const pull = { ...base, prepaid: null };
  assert.deepEqual(actionsFor(pull, SUBSCRIBER, 0n), ["setCap", "pause", "cancel"]);
  assert.deepEqual(actionsFor({ ...pull, status: "PastDue" }, SUBSCRIBER, 0n), ["setCap", "cancel"]);
  assert.deepEqual(actionsFor(pull, PROVIDER, 1_060n), ["charge", "providerCancel"]);
});

test("a cap below one period is flagged before the charge fails", () => {
  const pull = { ...base, prepaid: null };
  assert.match(capProblem(pull, 0n) ?? "", /No spending cap/);
  assert.match(capProblem(pull, 9n) ?? "", /less than one period/);
  assert.equal(capProblem(pull, 10n), null);
  assert.equal(capProblem(base, 0n), null);
  assert.equal(capProblem({ ...pull, status: "Cancelled" }, 0n), null);
});
