// The spending cap for pull-mode subscriptions is a SEP-41 allowance on the
// token itself. Native XLM's asset contract has no generated client here, so
// these calls are assembled by method name.

import { Address, contract, nativeToScVal, rpc, scValToNative } from "@stellar/stellar-sdk";
import { RPC_URL, XLM_SAC, clientOptions } from "../wallet";

// About 30 days of ledgers at ~5 s each. The cap lapses after this and the
// subscriber sets it again; native asset allowances cannot live forever.
const CAP_LEDGERS = 518_400;

export async function readAllowance(owner: string, spender: string): Promise<bigint> {
  const tx = await contract.AssembledTransaction.build({
    ...clientOptions(XLM_SAC, null),
    method: "allowance",
    args: [new Address(owner).toScVal(), new Address(spender).toScVal()],
    parseResultXdr: (value) => BigInt(scValToNative(value)),
  });
  return tx.result;
}

// Replaces any earlier cap for this spender; 0 stops all pulls.
export async function setAllowance(owner: string, spender: string, amount: bigint) {
  const { sequence } = await new rpc.Server(RPC_URL).getLatestLedger();
  const tx = await contract.AssembledTransaction.build({
    ...clientOptions(XLM_SAC, owner),
    method: "approve",
    args: [
      new Address(owner).toScVal(),
      new Address(spender).toScVal(),
      nativeToScVal(amount, { type: "i128" }),
      nativeToScVal(sequence + CAP_LEDGERS, { type: "u32" }),
    ],
    parseResultXdr: () => null,
  });
  return tx.signAndSend();
}
