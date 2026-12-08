"use client";

// Wallet connection, signing and the activity log shared by the contract pages.

import { useCallback, useEffect, useState } from "react";
import { Networks, nativeToScVal } from "@stellar/stellar-sdk";
import { AssembledTransaction } from "@stellar/stellar-sdk/contract";
import { StellarWalletsKit } from "@creit.tech/stellar-wallets-kit/sdk";
import { defaultModules } from "@creit.tech/stellar-wallets-kit/modules/utils";
import { networks } from "@soroban-forge/escrow-client";

export const RPC_URL = "https://soroban-testnet.stellar.org";
export const NETWORK_PASSPHRASE = networks.testnet.networkPassphrase;
export const CONTRACTS = networks.testnet.contracts;
export const EXPLORER = "https://stellar.expert/explorer/testnet";

// Native XLM's Stellar Asset Contract on testnet; the token the proofs used.
export const XLM_SAC = "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC";
const STROOPS_PER_XLM = BigInt(10_000_000);

export function xlmToStroops(value: string): bigint {
  const [whole, frac = ""] = value.trim().split(".");
  if (!/^\d+$/.test(whole || "0") || !/^\d*$/.test(frac) || frac.length > 7) {
    throw new Error(`"${value}" is not an XLM amount (up to 7 decimals).`);
  }
  return BigInt(whole || "0") * STROOPS_PER_XLM + BigInt(frac.padEnd(7, "0"));
}

export function formatXlm(stroops: bigint): string {
  const whole = stroops / STROOPS_PER_XLM;
  const frac = (stroops % STROOPS_PER_XLM).toString().padStart(7, "0").replace(/0+$/, "");
  return `${whole}${frac ? `.${frac}` : ""} XLM`;
}

export function shortAddress(value: string): string {
  return `${value.slice(0, 6)}…${value.slice(-4)}`;
}

export function formatTime(seconds: bigint): string {
  return new Date(Number(seconds) * 1000).toLocaleString();
}

async function sign(xdr: string, address: string, opts?: { networkPassphrase?: string; address?: string }) {
  const result = await StellarWalletsKit.signTransaction(xdr, {
    networkPassphrase: opts?.networkPassphrase ?? NETWORK_PASSPHRASE,
    address: opts?.address ?? address,
  });
  if (!result.signedTxXdr) throw new Error("The wallet did not return a signed transaction.");
  return { signedTxXdr: result.signedTxXdr };
}

// Options for a generated client. Without an account the client can still read
// (simulation uses a placeholder source), it just cannot sign.
export function clientOptions(contractId: string, account: string | null) {
  return {
    rpcUrl: RPC_URL,
    networkPassphrase: NETWORK_PASSPHRASE,
    contractId,
    ...(account
      ? {
          publicKey: account,
          signTransaction: (xdr: string, opts?: { networkPassphrase?: string; address?: string }) =>
            sign(xdr, account, opts),
        }
      : {}),
  };
}

// A SEP-41 `transfer` from the connected account, for contracts that are funded
// by a plain token transfer (vesting).
export async function transferToken(token: string, from: string, to: string, amount: bigint) {
  const tx = await AssembledTransaction.build({
    ...clientOptions(token, from),
    method: "transfer",
    args: [
      nativeToScVal(from, { type: "address" }),
      nativeToScVal(to, { type: "address" }),
      nativeToScVal(amount, { type: "i128" }),
    ],
    parseResultXdr: () => null,
  });
  return tx.signAndSend();
}

export type LogEntry = { id: number; time: string; text: string; error: boolean };
let nextLogId = 0;

export function useLog() {
  const [log, setLog] = useState<LogEntry[]>([]);
  const push = useCallback((text: string, error = false) => {
    setLog((prev) => [{ id: nextLogId++, time: new Date().toLocaleTimeString(), text, error }, ...prev]);
  }, []);
  return { log, push };
}

export function errorText(cause: unknown): string {
  const message = cause instanceof Error ? cause.message : String(cause);
  // Simulation errors carry the whole diagnostic dump; the first line is the useful part.
  return message.split("\n")[0].slice(0, 300);
}

export function useWallet(push: (text: string, error?: boolean) => void) {
  const [mounted, setMounted] = useState(false);
  const [account, setAccount] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // The wallet kit touches window, so it may only load after hydration.
  useEffect(() => {
    StellarWalletsKit.init({ modules: defaultModules() });
    StellarWalletsKit.setNetwork(Networks.TESTNET);
    setMounted(true);
  }, []);

  const connect = useCallback(async () => {
    setBusy(true);
    try {
      const { address } = await StellarWalletsKit.authModal();
      setAccount(address);
      push(`Connected ${shortAddress(address)} (testnet)`);
    } catch (cause) {
      push(`Wallet connect failed: ${errorText(cause)}`, true);
    } finally {
      setBusy(false);
    }
  }, [push]);

  const disconnect = useCallback(() => {
    void StellarWalletsKit.disconnect();
    setAccount(null);
    push("Disconnected.");
  }, [push]);

  const fund = useCallback(async () => {
    if (!account) return;
    setBusy(true);
    try {
      const res = await fetch(`https://friendbot.stellar.org/?addr=${encodeURIComponent(account)}`);
      push(res.ok ? "Friendbot sent 10,000 testnet XLM." : "Friendbot refused (the account may already be funded).", !res.ok);
    } catch (cause) {
      push(`Friendbot failed: ${errorText(cause)}`, true);
    } finally {
      setBusy(false);
    }
  }, [account, push]);

  return { mounted, account, busy, connect, disconnect, fund };
}

export type Wallet = ReturnType<typeof useWallet>;

export function WalletCard({ wallet }: { wallet: Wallet }) {
  return (
    <section className="card">
      <h2 className="card-title">Wallet</h2>
      {wallet.account ? (
        <div className="flex flex-wrap items-center gap-3">
          <span className="mono break-all">{wallet.account}</span>
          <button onClick={() => void wallet.fund()} disabled={wallet.busy} className="btn">
            Fund with Friendbot
          </button>
          <button onClick={wallet.disconnect} className="btn">
            Disconnect
          </button>
        </div>
      ) : (
        <>
          <button onClick={() => void wallet.connect()} disabled={!wallet.mounted || wallet.busy} className="btn btn-primary">
            {wallet.busy ? "Connecting…" : "Connect wallet"}
          </button>
          <p className="note">Any Stellar wallet on testnet. Reading works without one.</p>
        </>
      )}
    </section>
  );
}

export function ActivityLog({ log }: { log: LogEntry[] }) {
  return (
    <section className="mt-6">
      <h2 className="card-title">Activity</h2>
      <div className="log">
        {log.length === 0 ? (
          <p className="muted">Nothing yet.</p>
        ) : (
          log.map((entry) => (
            <p key={entry.id} className={entry.error ? "log-line log-error" : "log-line"}>
              <span className="muted">[{entry.time}] </span>
              {entry.text}
            </p>
          ))
        )}
      </div>
    </section>
  );
}
