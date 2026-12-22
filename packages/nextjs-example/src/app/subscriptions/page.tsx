"use client";

import { useCallback, useEffect, useState } from "react";
import { subscription } from "@soroban-forge/escrow-client";
import {
  ActivityLog,
  CONTRACTS,
  EXPLORER,
  WalletCard,
  XLM_SAC,
  clientOptions,
  errorText,
  formatTime,
  formatXlm,
  shortAddress,
  useLog,
  useWallet,
  xlmToStroops,
} from "../wallet";
import { UNITS, toSeconds, type Unit } from "../vesting/logic";
import {
  actionsFor,
  capProblem,
  createProblem,
  describePeriod,
  isPull,
  nextDue,
  type Action,
  type PayMode,
  type Status,
  type SubscriptionFacts,
} from "./logic";
import { readAllowance, setAllowance } from "./token";

const CONTRACT_ID = CONTRACTS.subscription;
const PAGE_SIZE = 50;

type Tx<T> = { result: { isOk(): boolean; unwrap(): T; unwrapErr(): { message: string } } };
type Sent = { sendTransactionResponse?: { hash?: string }; getTransactionResponse?: { txHash?: string } };

function unwrap<T>(tx: Tx<T>): T {
  if (!tx.result.isOk()) throw new Error(tx.result.unwrapErr().message);
  return tx.result.unwrap();
}

function txHash(sent: Sent): string {
  return sent.sendTransactionResponse?.hash ?? sent.getTransactionResponse?.txHash ?? "?";
}

function client(account: string | null) {
  return new subscription.Client(clientOptions(CONTRACT_ID, account));
}

function toFacts(s: subscription.Subscription): SubscriptionFacts {
  return {
    subscriber: s.subscriber,
    provider: s.provider,
    status: s.status.tag as Status,
    amount: s.amount,
    period: s.period,
    lastCharged: s.last_charged,
    prepaid: s.prepaid_balance ?? null,
  };
}

const ACTION_LABEL: Record<Action, string> = {
  charge: "Charge this period",
  deposit: "Add to balance",
  withdraw: "Withdraw from balance",
  setCap: "Set spending cap",
  pause: "Pause",
  resume: "Resume",
  cancel: "Cancel and refund balance",
  providerCancel: "Cancel (refunds the subscriber)",
};

export default function SubscriptionsPage() {
  const { log, push } = useLog();
  const wallet = useWallet(push);
  const account = wallet.account;

  const [provider, setProvider] = useState("");
  const [amount, setAmount] = useState("1");
  const [period, setPeriod] = useState("1");
  const [periodUnit, setPeriodUnit] = useState<Unit>("minutes");
  const [mode, setMode] = useState<PayMode>("prepaid");
  const [upfrontText, setUpfrontText] = useState("3");

  const [lookup, setLookup] = useState("");
  const [subId, setSubId] = useState<bigint | null>(null);
  const [facts, setFacts] = useState<SubscriptionFacts | null>(null);
  const [failed, setFailed] = useState(0);
  // Pull mode only: what the subscriber still lets the contract spend.
  const [capLeft, setCapLeft] = useState<bigint | null>(null);
  const [mine, setMine] = useState<{ paying: bigint[]; paid: bigint[] } | null>(null);
  const [moveAmount, setMoveAmount] = useState("1");
  const [busy, setBusy] = useState(false);
  const [now, setNow] = useState(() => BigInt(Math.floor(Date.now() / 1000)));

  useEffect(() => {
    const timer = setInterval(() => setNow(BigInt(Math.floor(Date.now() / 1000))), 1000);
    return () => clearInterval(timer);
  }, []);

  const open = useCallback(
    async (id: bigint) => {
      setBusy(true);
      try {
        const s = unwrap(await client(null).get_subscription({ subscription_id: id }));
        const next = toFacts(s);
        setCapLeft(isPull(next) ? await readAllowance(next.subscriber, CONTRACT_ID) : null);
        setFacts(next);
        setFailed(s.failed_attempts);
        setSubId(id);
        setLookup(id.toString());
      } catch (cause) {
        setFacts(null);
        setSubId(null);
        push(`Subscription #${id} not found: ${errorText(cause)}`, true);
      } finally {
        setBusy(false);
      }
    },
    [push],
  );

  const loadMine = useCallback(async () => {
    if (!account) return;
    try {
      const c = client(null);
      const [paying, paid] = await Promise.all([
        c.subscriptions_for_subscriber({ subscriber: account, offset: 0, limit: PAGE_SIZE }).then(unwrap),
        c.subscriptions_for_provider({ provider: account, offset: 0, limit: PAGE_SIZE }).then(unwrap),
      ]);
      setMine({ paying: paying.map((s) => s.subscription_id), paid: paid.map((s) => s.subscription_id) });
    } catch (cause) {
      push(`Could not list your subscriptions: ${errorText(cause)}`, true);
    }
  }, [account, push]);

  useEffect(() => {
    setMine(null);
    void loadMine();
  }, [loadMine]);

  async function create() {
    if (!account) return;
    let perPeriod: bigint, seconds: bigint, upfront: bigint;
    try {
      perPeriod = xlmToStroops(amount);
      seconds = toSeconds(period, periodUnit);
      upfront = xlmToStroops(upfrontText);
    } catch (cause) {
      push(errorText(cause), true);
      return;
    }
    const problem = createProblem({ provider, amount: perPeriod, period: seconds, mode, upfront });
    if (problem) {
      push(problem, true);
      return;
    }
    setBusy(true);
    try {
      const sub = await (
        await client(account).subscribe({
          subscriber: account,
          provider: provider.trim(),
          token: XLM_SAC,
          amount: perPeriod,
          period: seconds,
        })
      ).signAndSend();
      const id = unwrap(sub);
      push(`Subscription #${id} created. Tx ${txHash(sub)}`);
      if (mode === "prepaid") {
        // The first deposit switches the subscription to prepaid mode; charges
        // are paid from this balance.
        const dep = await (await client(account).deposit({ subscription_id: id, amount: upfront })).signAndSend();
        unwrap(dep);
        push(`Prepaid ${formatXlm(upfront)} into subscription #${id}. Tx ${txHash(dep)}`);
      } else {
        const cap = await setAllowance(account, CONTRACT_ID, upfront);
        push(`Spending cap set: the contract may charge up to ${formatXlm(upfront)} from your account. Tx ${txHash(cap)}`);
      }
      await open(id);
      await loadMine();
    } catch (cause) {
      push(`Subscribe failed: ${errorText(cause)}`, true);
    } finally {
      setBusy(false);
    }
  }

  async function act(action: Action) {
    if (!account || subId === null) return;
    let stroops = BigInt(0);
    if (action === "deposit" || action === "withdraw" || action === "setCap") {
      try {
        stroops = xlmToStroops(moveAmount);
      } catch (cause) {
        push(errorText(cause), true);
        return;
      }
    }
    setBusy(true);
    if (action === "setCap") {
      // A token call, not a subscription call: it returns nothing to unwrap.
      try {
        const sent = await setAllowance(account, CONTRACT_ID, stroops);
        push(`Spending cap set to ${formatXlm(stroops)}. Tx ${txHash(sent)}`);
        await open(subId);
      } catch (cause) {
        push(`${ACTION_LABEL[action]} failed: ${errorText(cause)}`, true);
      } finally {
        setBusy(false);
      }
      return;
    }
    try {
      const c = client(account);
      const args = { subscription_id: subId };
      const sent = await (async (): Promise<Sent & Tx<unknown>> => {
        switch (action) {
          case "charge":
            return (await c.charge(args)).signAndSend();
          case "deposit":
            return (await c.deposit({ ...args, amount: stroops })).signAndSend();
          case "withdraw":
            return (await c.withdraw_balance({ ...args, amount: stroops })).signAndSend();
          case "pause":
            return (await c.pause(args)).signAndSend();
          case "resume":
            return (await c.resume(args)).signAndSend();
          case "cancel":
            return (await c.cancel(args)).signAndSend();
          case "providerCancel":
            return (await c.cancel_by_provider(args)).signAndSend();
        }
      })();
      const value = unwrap(sent);
      const detail = action === "charge" && typeof value === "bigint" ? ` (${formatXlm(value)} charged)` : "";
      push(`${ACTION_LABEL[action]} confirmed${detail}. Tx ${txHash(sent)}`);
      await open(subId);
      await loadMine();
    } catch (cause) {
      push(`${ACTION_LABEL[action]} failed: ${errorText(cause)}`, true);
    } finally {
      setBusy(false);
    }
  }

  const actions = facts ? actionsFor(facts, account, now) : [];
  const moves = actions.includes("deposit") || actions.includes("withdraw") || actions.includes("setCap");
  const capWarning = facts && capLeft !== null ? capProblem(facts, capLeft) : null;

  return (
    <main className="site-container app-page">
      <h1 className="page-title">Subscriptions</h1>
      <p className="page-sub">
        Pay someone a fixed amount of XLM every period, on Stellar testnet. Each period the provider charges one
        period&apos;s amount, either from a balance the subscriber prepaid into the contract, or straight from the
        subscriber&apos;s account up to a spending cap they set. The subscriber can pause or cancel at any time.
        <br />
        Contract{" "}
        <a className="mono-link break" href={`${EXPLORER}/contract/${CONTRACT_ID}`}>
          {CONTRACT_ID}
        </a>
      </p>

      <WalletCard wallet={wallet} />

      <div className="grid gap-6 lg:grid-cols-2">
        <section className="card">
          <h2 className="card-title">Subscribe</h2>
          <div className="space-y-2">
            <label className="field">
              Provider (G…)
              <input
                value={provider}
                onChange={(e) => setProvider(e.target.value)}
                placeholder="who gets paid"
                className="input"
              />
            </label>
            <label className="field">
              Amount per period (XLM)
              <input value={amount} onChange={(e) => setAmount(e.target.value)} className="input" />
            </label>
            <label className="field">
              Period
              <span className="flex gap-2">
                <input value={period} onChange={(e) => setPeriod(e.target.value)} className="input flex-1" />
                <select
                  value={periodUnit}
                  onChange={(e) => setPeriodUnit(e.target.value as Unit)}
                  className="input"
                  style={{ width: "auto" }}
                >
                  {Object.keys(UNITS).map((unit) => (
                    <option key={unit}>{unit}</option>
                  ))}
                </select>
              </span>
            </label>
            <label className="field">
              How to pay
              <select value={mode} onChange={(e) => setMode(e.target.value as PayMode)} className="input">
                <option value="prepaid">Prepay a balance into the contract</option>
                <option value="pull">Charge my account each period, up to a cap</option>
              </select>
            </label>
            <label className="field">
              {mode === "prepaid" ? "Prepay now (XLM)" : "Spending cap (XLM)"}
              <input value={upfrontText} onChange={(e) => setUpfrontText(e.target.value)} className="input" />
            </label>
            <span className="hint">
              {mode === "prepaid"
                ? "Two signatures: one to subscribe, one to prepay. Unused balance comes back when you cancel."
                : "Two signatures: one to subscribe, one to let the contract charge up to the cap from your account for about 30 days. The XLM stays in your account until each charge."}{" "}
              The first charge is due one period from now.
            </span>
            <button onClick={() => void create()} disabled={!account || busy} className="btn btn-primary btn-block">
              {!account ? "Connect a wallet to subscribe" : mode === "prepaid" ? "Subscribe and prepay" : "Subscribe and set cap"}
            </button>
          </div>
        </section>

        <section className="card">
          <h2 className="card-title">Find a subscription</h2>
          <div className="flex gap-2">
            <input
              value={lookup}
              onChange={(e) => setLookup(e.target.value)}
              placeholder="subscription id"
              className="input flex-1"
            />
            <button
              onClick={() => /^\d+$/.test(lookup.trim()) && void open(BigInt(lookup.trim()))}
              disabled={busy}
              className="btn"
            >
              Look up
            </button>
          </div>
          <p className="note">Reading needs no wallet.</p>
          {account && (
            <div className="mt-4">
              <h3>Your subscriptions</h3>
              {mine === null ? (
                <p className="note">Loading…</p>
              ) : mine.paying.length + mine.paid.length === 0 ? (
                <p className="note">This wallet pays and receives no subscriptions yet.</p>
              ) : (
                <>
                  <IdList label="You pay" ids={mine.paying} onOpen={open} />
                  <IdList label="You are paid" ids={mine.paid} onOpen={open} />
                </>
              )}
            </div>
          )}
        </section>
      </div>

      {facts && subId !== null && (
        <section className="card mt-6">
          <div className="flex flex-wrap items-center gap-3">
            <h2 className="card-title" style={{ margin: 0 }}>
              Subscription #{subId.toString()}
            </h2>
            <span className={facts.status === "PastDue" ? "badge badge-alert" : "badge"}>
              {facts.status === "PastDue" ? "Past due" : facts.status}
            </span>
            <button onClick={() => void open(subId)} disabled={busy} className="btn btn-sm">
              Refresh
            </button>
          </div>

          <dl className="facts mt-4">
            <Fact label="Price">
              {formatXlm(facts.amount)} every {describePeriod(facts.period)}
            </Fact>
            {isPull(facts) ? (
              <Fact label="Paid from">
                the subscriber&apos;s account, up to a spending cap
                {capLeft !== null && <> · {formatXlm(capLeft)} left (shared by their pull subscriptions here)</>}
              </Fact>
            ) : (
              <Fact label="Prepaid balance">{formatXlm(facts.prepaid ?? BigInt(0))}</Fact>
            )}
            {facts.status !== "Cancelled" && facts.status !== "Paused" && (
              <Fact label="Next charge due">
                {formatTime(nextDue(facts))}
                {now >= nextDue(facts) ? " (due now)" : ""}
              </Fact>
            )}
            {failed > 0 && <Fact label="Failed charges">{failed} (cancelled after 3)</Fact>}
            <Fact label="Subscriber">
              <Account value={facts.subscriber} you={account} />
            </Fact>
            <Fact label="Provider">
              <Account value={facts.provider} you={account} />
            </Fact>
          </dl>

          {actions.length === 0 ? (
            <p className="note">
              {!account
                ? "Connect the subscriber's or provider's wallet to act on this subscription."
                : facts.status === "Cancelled"
                  ? "This subscription is cancelled."
                  : "Nothing this wallet can do on this subscription right now."}
            </p>
          ) : (
            <div className="flex flex-wrap items-end gap-2">
              {moves && (
                <input
                  value={moveAmount}
                  onChange={(e) => setMoveAmount(e.target.value)}
                  className="input"
                  style={{ width: "8rem" }}
                  aria-label={actions.includes("setCap") ? "New spending cap in XLM" : "XLM to add or withdraw"}
                />
              )}
              {actions.map((action) => (
                <button
                  key={action}
                  onClick={() => void act(action)}
                  disabled={busy}
                  className={
                    action === "charge"
                      ? "btn btn-primary"
                      : action === "cancel" || action === "providerCancel"
                        ? "btn btn-danger"
                        : "btn"
                  }
                >
                  {ACTION_LABEL[action]}
                </button>
              ))}
            </div>
          )}
          {account === facts.provider && !actions.includes("charge") && facts.status !== "Cancelled" && (
            <p className="note">
              {facts.status === "Paused"
                ? "Paused subscriptions cannot be charged."
                : "You can charge once the next charge is due."}
            </p>
          )}
        </section>
      )}

      <ActivityLog log={log} />
    </main>
  );
}

function IdList({ label, ids, onOpen }: { label: string; ids: bigint[]; onOpen: (id: bigint) => void }) {
  if (ids.length === 0) return null;
  return (
    <div className="mt-2 flex flex-wrap items-center gap-2">
      <span className="label">{label}</span>
      {ids.map((id) => (
        <button key={id.toString()} onClick={() => void onOpen(id)} className="chip">
          #{id.toString()}
        </button>
      ))}
    </div>
  );
}

function Fact({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

function Account({ value, you }: { value: string; you: string | null }) {
  return (
    <a className="mono-link" href={`${EXPLORER}/account/${value}`} title={value}>
      {shortAddress(value)}
      {value === you ? " (you)" : ""}
    </a>
  );
}
