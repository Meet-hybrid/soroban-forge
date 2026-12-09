import test from "node:test";
import assert from "node:assert/strict";

import { isContract, parseOwners, txActions, walletProblem, type TxFacts } from "./logic.ts";

const A = "GA4I6SN3YCIH7NX2ZUJVADZPLIUNND6WJVTASLEFRXEHFGUQQRPMEJK5";
const B = "GDL3CW4ZOYLZ6IX63MPWIOZYJHBTXRIPLGVUIK7EWND7IW73UD2O4756";
const OUTSIDER = "GD4IIK2RGRG34QU5PCLFBS7ZC7UE2MESL2ZP2FARNPLAMQKJ3ALMQIKD";

test("owners parse from lines, commas or spaces", () => {
  assert.deepEqual(parseOwners(`${A}\n ${B} \n\n`), [A, B]);
  assert.deepEqual(parseOwners(`${A}, ${B}`), [A, B]);
  assert.deepEqual(parseOwners("   "), []);
});

test("wallet rules match initialize", () => {
  assert.equal(walletProblem([A, B], 2), null);
  assert.equal(walletProblem([A], 1), null);
  assert.match(walletProblem([], 1) ?? "", /at least one owner/);
  assert.match(walletProblem([A, "nope"], 1) ?? "", /not a Stellar account/);
  assert.match(walletProblem([A, A], 1) ?? "", /only once/);
  assert.match(walletProblem([A, B], 0) ?? "", /at least 1/);
  assert.match(walletProblem([A, B], 3) ?? "", /cannot be more/);
});

test("contract ids are told apart from accounts", () => {
  assert.equal(isContract("CAKJPYC3GBPWN5PS52PJSJP7CBWJ2ERRULW2ZOSTZX5KMKKU7ZYHIOV2"), true);
  assert.equal(isContract(A), false);
});

test("tx actions follow ownership, votes and the threshold", () => {
  const owners = [A, B];
  const fresh: TxFacts = { submitter: A, status: "Pending", confirmations: [], rejections: [] };
  assert.deepEqual(txActions(fresh, null, owners, 2), []);
  assert.deepEqual(txActions(fresh, A, owners, 2), ["confirm", "reject", "cancel"]);
  assert.deepEqual(txActions(fresh, B, owners, 2), ["confirm", "reject"]);
  assert.deepEqual(txActions(fresh, OUTSIDER, owners, 2), []);

  const half = { ...fresh, confirmations: [A] };
  assert.deepEqual(txActions(half, A, owners, 2), ["cancel"]);
  assert.deepEqual(txActions(half, B, owners, 2), ["confirm", "reject"]);

  // Once the threshold is met anyone may execute, even a non-owner.
  const ready = { ...fresh, confirmations: [A, B] };
  assert.deepEqual(txActions(ready, OUTSIDER, owners, 2), ["execute"]);
  assert.deepEqual(txActions(ready, A, owners, 2), ["execute", "cancel"]);

  // A rejection or a final status ends everything.
  assert.deepEqual(txActions({ ...ready, rejections: [B] }, OUTSIDER, owners, 2), []);
  assert.deepEqual(txActions({ ...ready, status: "Executed" }, A, owners, 2), []);
});
