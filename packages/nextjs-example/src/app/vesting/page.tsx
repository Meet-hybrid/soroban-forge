"use client";

import { useCallback, useEffect, useState } from "react";
import { vesting } from "@soroban-forge/escrow-client";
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
import {
  UNITS,
  actionsFor,
  createProblem,
  isAccount,
  percent,
  toSeconds,
  vestedAt,
  type Action,
  type ScheduleFacts,
  type Status,
  type Unit,
} from "./logic";

const CONTRACT_ID = CONTRACTS.vesting;
const PAGE_SIZE = 100;

type Tx<T> = { result: { isOk(): boolean; unwrap(): T; unwrapErr(): { message: string } } };

function client(account: string | null) {
  return new vesting.Client(clientOptions(CONTRACT_ID, account));
}

// Simulated reads return a contract Result; turn its error into a thrown one.
function unwrap<T>(tx: Tx<T>): T {
  if (!tx.result.isOk()) throw new Error(tx.result.unwrapErr().message);
  return tx.result.unwrap();
}

type Sent<T> = {
  result: { isOk(): boolean; unwrap(): T; unwrapErr(): { message: string } };
  sendTransactionResponse?: { hash?: string };
  getTransactionResponse?: { txHash?: string };
};

function txHash<T>(sent: Sent<T>): string | undefined {
  return sent.sendTransactionResponse?.hash ?? sent.getTransactionResponse?.txHash;
}

async function loadFacts(id: bigint, account: string | null): Promise<ScheduleFacts> {
  const c = client(null);
  // get_status, not the stored status: Locked/Vesting depend on the time.
  const [schedule, status, claimable, pending, yours] = await Promise.all([
    c.get_schedule({ schedule_id: id }).then(unwrap),
    c.get_status({ schedule_id: id }).then(unwrap),
    c.claimable({ schedule_id: id }).then(unwrap),
    c.pending_beneficiary({ schedule_id: id }).then(unwrap),
    account ? c.claimable_for({ schedule_id: id, beneficiary: account }).then(unwrap) : Promise.resolve(BigInt(0)),
  ]);
  return {
    funder: schedule.funder,
    beneficiary: schedule.beneficiary,
    pending: pending ?? null,
    status: status.tag as Status,
    start: schedule.start,
    cliff: schedule.cliff,
    duration: schedule.duration,
    total: schedule.total_amount,
    claimed: schedule.claimed,
    claimable,
    yours,
    revokedVested: schedule.revoked_vested ?? null,
  };
}

const ACTION_LABEL: Record<Action, string> = {
  claim: "Claim",
  revoke: "Revoke",
  refund: "Refund unvested to funder",
  propose: "Propose new beneficiary",
  cancel: "Cancel proposed beneficiary",
  accept: "Accept as new beneficiary",
};

export default function VestingPage() {
  const { log, push } = useLog();
  const wallet = useWallet(push);
  const account = wallet.account;

  const [beneficiary, setBeneficiary] = useState("");
  const [amount, setAmount] = useState("100");
  const [cliff, setCliff] = useState("1");
  const [cliffUnit, setCliffUnit] = useState<Unit>("minutes");
  const [duration, setDuration] = useState("5");
  const [durationUnit, setDurationUnit] = useState<Unit>("minutes");

  const [lookup, setLookup] = useState("");
  const [scheduleId, setScheduleId] = useState<bigint | null>(null);
  const [facts, setFacts] = useState<ScheduleFacts | null>(null);
  const [newBeneficiary, setNewBeneficiary] = useState("");
  const [mine, setMine] = useState<{ funded: bigint[]; receiving: bigint[] } | null>(null);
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
        setFacts(await loadFacts(id, account));
        setScheduleId(id);
        setLookup(id.toString());
      } catch (cause) {
        setFacts(null);
        setScheduleId(null);
        push(`Schedule #${id} not found or not a linear schedule: ${errorText(cause)}`, true);
      } finally {
        setBusy(false);
      }
    },
    [account, push],
  );

  // Re-read the open schedule when the wallet changes: "yours" is per account.
  useEffect(() => {
    if (scheduleId !== null) void open(scheduleId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [account]);

  const loadMine = useCallback(async () => {
    if (!account) return;
    try {
      const c = client(null);
      const [funded, receiving] = await Promise.all([
        c.schedules_for_funder({ funder: account, offset: 0, limit: PAGE_SIZE }).then(unwrap),
        c.schedules_for_beneficiary({ beneficiary: account, offset: 0, limit: PAGE_SIZE }).then(unwrap),
      ]);
      setMine({ funded, receiving });
    } catch (cause) {
      push(`Could not list your schedules: ${errorText(cause)}`, true);
    }
  }, [account, push]);

  useEffect(() => {
    setMine(null);
    void loadMine();
  }, [loadMine]);

  async function create() {
    if (!account) return;
    let total: bigint, cliffSeconds: bigint, durationSeconds: bigint;
    try {
      total = xlmToStroops(amount);
      cliffSeconds = toSeconds(cliff, cliffUnit);
      durationSeconds = toSeconds(duration, durationUnit);
    } catch (cause) {
      push(errorText(cause), true);
      return;
    }
    const problem = createProblem({
      funder: account,
      beneficiary,
      amount: total,
      cliff: cliffSeconds,
      duration: durationSeconds,
    });
    if (problem) {
      push(problem, true);
      return;
    }
    setBusy(true);
    try {
      // A batch of one: only the funder signs, and the total moves from the
      // funder into the contract in this same transaction.
      const tx = await client(account).create_schedules_batch({
        funder: account,
        schedules: [
          {
            beneficiary: beneficiary.trim(),
            token: XLM_SAC,
            total_amount: total,
            cliff: cliffSeconds,
            duration: durationSeconds,
          },
        ],
      });
      const sent = await tx.signAndSend();
      const [id] = unwrap(sent);
      push(`Schedule #${id} created; ${formatXlm(total)} moved from your wallet into the contract. Tx ${txHash(sent) ?? "?"}`);
      await open(id);
      await loadMine();
    } catch (cause) {
      push(`Create failed: ${errorText(cause)}`, true);
    } finally {
      setBusy(false);
    }
  }

  async function act(action: Action) {
    if (!account || scheduleId === null) return;
    if (action === "propose" && !isAccount(newBeneficiary)) {
      push("The new beneficiary must be a Stellar account address (G…).", true);
      return;
    }
    setBusy(true);
    try {
      const c = client(account);
      const args = { schedule_id: scheduleId };
      const sent = await (async () => {
        switch (action) {
          case "claim":
            // claim_for, not claim: it also pays a former beneficiary.
            return (await c.claim_for({ ...args, beneficiary: account })).signAndSend();
          case "revoke":
            return (await c.revoke(args)).signAndSend();
          case "refund":
            return (await c.refund_revoked(args)).signAndSend();
          case "propose":
            return (await c.propose_reassignment({ ...args, new_beneficiary: newBeneficiary.trim() })).signAndSend();
          case "cancel":
            return (await c.cancel_reassignment(args)).signAndSend();
          case "accept":
            return (await c.accept_reassignment(args)).signAndSend();
        }
      })();
      const value = unwrap(sent as Sent<unknown>);
      const paid = typeof value === "bigint" ? ` (${formatXlm(value)})` : "";
      push(`${ACTION_LABEL[action]} confirmed${paid}. Tx ${txHash(sent as Sent<unknown>) ?? "?"}`);
      await open(scheduleId);
      await loadMine();
    } catch (cause) {
      push(`${ACTION_LABEL[action]} failed: ${errorText(cause)}`, true);
    } finally {
      setBusy(false);
    }
  }

  const vested = facts ? vestedAt(facts, now) : BigInt(0);
  const actions = facts ? actionsFor(facts, account) : [];

  return (
    <main className="site-container app-page">
      <h1 className="page-title">Vesting</h1>
      <p className="page-sub">
        Lock XLM for someone and release it over time, on Stellar testnet. Creating a schedule is the deposit: the
        funder signs and the full amount moves into the contract in the same transaction.
        <br />
        Contract{" "}
        <a className="mono-link break" href={`${EXPLORER}/contract/${CONTRACT_ID}`}>
          {CONTRACT_ID}
        </a>
      </p>

      <WalletCard wallet={wallet} />

      <div className="grid gap-6 lg:grid-cols-2">
        <section className="card">
          <h2 className="card-title">Create a schedule</h2>
          <div className="space-y-2">
            <label className="field">
              Beneficiary (G…)
              <input
                value={beneficiary}
                onChange={(e) => setBeneficiary(e.target.value)}
                placeholder="who receives the XLM"
                className="input"
              />
            </label>
            <label className="field">
              Amount (XLM)
              <input value={amount} onChange={(e) => setAmount(e.target.value)} className="input" />
            </label>
            <DurationField label="Cliff" value={cliff} unit={cliffUnit} onValue={setCliff} onUnit={setCliffUnit} />
            <DurationField
              label="Duration"
              value={duration}
              unit={durationUnit}
              onValue={setDuration}
              onUnit={setDurationUnit}
            />
            <span className="hint">
              Nothing is claimable before the cliff; from the cliff to the end of the duration the amount unlocks
              linearly. Token: native XLM.
            </span>
            <button onClick={() => void create()} disabled={!account || busy} className="btn btn-primary btn-block">
              {account ? "Create and fund" : "Connect a wallet to create"}
            </button>
          </div>
        </section>

        <section className="card">
          <h2 className="card-title">Find a schedule</h2>
          <div className="flex gap-2">
            <input
              value={lookup}
              onChange={(e) => setLookup(e.target.value)}
              placeholder="schedule id"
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
              <h3>Your schedules</h3>
              {mine === null ? (
                <p className="note">Loading…</p>
              ) : mine.funded.length + mine.receiving.length === 0 ? (
                <p className="note">This wallet funds and receives no schedules yet.</p>
              ) : (
                <>
                  <IdList label="You fund" ids={mine.funded} onOpen={open} />
                  <IdList label="You receive" ids={mine.receiving} onOpen={open} />
                </>
              )}
            </div>
          )}
        </section>
      </div>

      {facts && scheduleId !== null && (
        <section className="card mt-6">
          <div className="flex flex-wrap items-center gap-3">
            <h2 className="card-title" style={{ margin: 0 }}>
              Schedule #{scheduleId.toString()}
            </h2>
            <span className={facts.status === "Revoked" ? "badge badge-alert" : "badge"}>{facts.status}</span>
            <button onClick={() => void open(scheduleId)} disabled={busy} className="btn btn-sm">
              Refresh
            </button>
          </div>

          <div className="progress mt-4" aria-label="Vested and claimed">
            <div className="progress-vested" style={{ width: `${percent(vested, facts.total)}%` }} />
            <div className="progress-claimed" style={{ width: `${percent(facts.claimed, facts.total)}%` }} />
          </div>
          <p className="note">
            {formatXlm(facts.claimed)} claimed · {formatXlm(vested)} vested · {formatXlm(facts.total)} total
            {facts.revokedVested !== null && " · frozen at revocation"}
          </p>

          <dl className="facts mt-4">
            <Fact label="Claimable by the beneficiary">{formatXlm(facts.claimable)}</Fact>
            {account && account !== facts.beneficiary && facts.yours > BigInt(0) && (
              <Fact label="Yours to claim">
                {formatXlm(facts.yours)} (vested before this schedule was reassigned)
              </Fact>
            )}
            <Fact label="Funder">
              <Account value={facts.funder} you={account} />
            </Fact>
            <Fact label="Beneficiary">
              <Account value={facts.beneficiary} you={account} />
            </Fact>
            {facts.pending && (
              <Fact label="Proposed beneficiary">
                <Account value={facts.pending} you={account} />
              </Fact>
            )}
            <Fact label="Started">{formatTime(facts.start)}</Fact>
            <Fact label="Cliff ends">{formatTime(facts.start + facts.cliff)}</Fact>
            <Fact label="Fully vested">{formatTime(facts.start + facts.duration)}</Fact>
          </dl>

          {actions.length === 0 ? (
            <p className="note">
              {account
                ? "Nothing this wallet can do on this schedule right now."
                : "Connect the funder's or beneficiary's wallet to act on this schedule."}
            </p>
          ) : (
            <div className="flex flex-wrap items-end gap-2">
              {actions.includes("propose") && (
                <input
                  value={newBeneficiary}
                  onChange={(e) => setNewBeneficiary(e.target.value)}
                  placeholder="new beneficiary (G…)"
                  className="input flex-1"
                />
              )}
              {actions.map((action) => (
                <button
                  key={action}
                  onClick={() => void act(action)}
                  disabled={busy}
                  className={action === "revoke" ? "btn btn-danger" : action === "claim" ? "btn btn-primary" : "btn"}
                >
                  {ACTION_LABEL[action]}
                </button>
              ))}
            </div>
          )}
          {actions.includes("revoke") && (
            <p className="note">
              Revoking freezes what has vested so far for the beneficiary; the rest can then be refunded to you.
            </p>
          )}
        </section>
      )}

      <ActivityLog log={log} />
    </main>
  );
}

function DurationField(props: {
  label: string;
  value: string;
  unit: Unit;
  onValue: (value: string) => void;
  onUnit: (unit: Unit) => void;
}) {
  return (
    <label className="field">
      {props.label}
      <span className="flex gap-2">
        <input value={props.value} onChange={(e) => props.onValue(e.target.value)} className="input flex-1" />
        <select value={props.unit} onChange={(e) => props.onUnit(e.target.value as Unit)} className="input" style={{ width: "auto" }}>
          {Object.keys(UNITS).map((unit) => (
            <option key={unit}>{unit}</option>
          ))}
        </select>
      </span>
    </label>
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
