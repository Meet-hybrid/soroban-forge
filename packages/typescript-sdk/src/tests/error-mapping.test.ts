import test from "node:test";
import assert from "node:assert/strict";

import {
  ForgeSdkError,
  decodeContractResult,
  decodeForgeReceipt,
  pollTransactionStatus,
  signAndSend,
  simulate,
} from "../../dist/index.js";
import { FORGE_ERRORS } from "../../dist/errors.generated.js";

test("every registry error code maps to its name", () => {
  const codes = Object.keys(FORGE_ERRORS).map(Number);
  assert.ok(codes.length > 0);

  for (const code of codes) {
    // Contract errors arrive as an object, a bare number or a bigint code.
    for (const error of [code, { code }, { code: BigInt(code) }]) {
      const decoded = decodeContractResult({ ok: false, error });
      assert.equal(decoded.ok, false);
      if (!decoded.ok) {
        assert.equal(decoded.error.code, code);
        assert.equal(decoded.error.name, FORGE_ERRORS[code]);
        assert.equal(decoded.error.message, FORGE_ERRORS[code]);
      }
    }
  }
});

test("unrecognised and malformed errors are reported without a false name", () => {
  const unknown = { ok: false, error: { code: 999 } };
  const cases: Array<[unknown, string]> = [
    [unknown, "Unknown contract error"],
    [{ ok: false, error: 999 }, "Unknown contract error"],
    [{ ok: false, error: "boom" }, "Unknown contract error"],
    [{ ok: false, error: { message: "custom detail" } }, "custom detail"],
    [{ value: 1 }, "Malformed contract result payload"],
    [null, "Malformed contract result payload"],
  ];

  for (const [raw, message] of cases) {
    const decoded = decodeContractResult(raw);
    assert.equal(decoded.ok, false);
    if (!decoded.ok) {
      assert.equal(decoded.error.name, undefined);
      assert.equal(decoded.error.message, message);
    }
  }
});

test("decodeForgeReceipt covers return values, events and inconsistent receipts", () => {
  assert.deepEqual(
    decodeForgeReceipt({ status: "SUCCESS", returnValue: 7, diagnosticEventsXdr: ["e"] }),
    { stage: "success", value: 7, events: ["e"] },
  );

  const contradictory = { status: "FAILURE", result: { ok: true, value: 1 } };
  assert.deepEqual(decodeForgeReceipt(contradictory), {
    stage: "contract_error",
    error: { message: "Transaction failed", raw: contradictory },
    events: [],
  });

  assert.equal(decodeForgeReceipt({ status: "PENDING" }).stage, "malformed_receipt");
  assert.equal(decodeForgeReceipt({ status: "SUCCESS" }).stage, "malformed_receipt");
  assert.equal(decodeForgeReceipt({}).stage, "malformed_receipt");
});

test("simulate returns a simulation_failed outcome instead of throwing", async () => {
  const failure = new Error("host trapped");
  const outcome = (await simulate(async () => {
    throw failure;
  })) as unknown;
  assert.deepEqual(outcome, {
    stage: "simulation_failed",
    error: { message: "host trapped", raw: failure },
  });
});

test("signAndSend wraps submission errors in ForgeSdkError", async () => {
  const failure = new Error("tx rejected");
  const assembled = {
    async signAndSend() {
      throw failure;
    },
  } as never;

  await assert.rejects(
    signAndSend(assembled, (async () => ({ signedTxXdr: "" })) as never),
    (error: unknown) =>
      error instanceof ForgeSdkError &&
      error.stage === "submission_failed" &&
      error.message === "tx rejected" &&
      error.raw === failure,
  );
});

test("pollTransactionStatus stops at the time limit without polling", async () => {
  let calls = 0;
  const poller = {
    async getTransaction() {
      calls += 1;
      return { status: "NOT_FOUND" } as never;
    },
  };

  await assert.rejects(
    pollTransactionStatus(poller, "fixture", { timeoutMs: 0 }),
    (error: unknown) => error instanceof ForgeSdkError && error.stage === "timeout",
  );
  assert.equal(calls, 0);
});
