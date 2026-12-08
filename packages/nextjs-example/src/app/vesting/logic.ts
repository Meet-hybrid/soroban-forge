// Pure helpers for the vesting page: form parsing, schedule progress and which
// actions the connected account may take. No SDK imports, so they run under
// `node --test` without a bundler.

// Mirrors MAX_VESTING_DURATION in crates/vesting/src/lib.rs (ten years).
export const MAX_DURATION_SECONDS = BigInt(10 * 365 * 24 * 60 * 60);

export const UNITS = { seconds: 1, minutes: 60, hours: 3_600, days: 86_400 } as const;
export type Unit = keyof typeof UNITS;

export type Status = "Locked" | "Vesting" | "Completed" | "Revoked";

export function toSeconds(value: string, unit: Unit): bigint {
  const trimmed = value.trim();
  if (!/^\d+$/.test(trimmed)) throw new Error(`"${value}" is not a whole number of ${unit}.`);
  return BigInt(trimmed) * BigInt(UNITS[unit]);
}

export function isAccount(value: string): boolean {
  return /^G[A-Z2-7]{55}$/.test(value.trim());
}

// Returns the first problem with a create request, or null when the contract
// should accept it. Same rules as the contract's validation.
export function createProblem(input: {
  funder: string;
  beneficiary: string;
  amount: bigint;
  cliff: bigint;
  duration: bigint;
}): string | null {
  if (!isAccount(input.beneficiary)) return "The beneficiary must be a Stellar account address (G…).";
  if (input.beneficiary.trim() === input.funder) return "The beneficiary cannot be the funder.";
  if (input.amount <= BigInt(0)) return "The amount must be more than 0.";
  if (input.duration <= BigInt(0)) return "The duration must be more than 0.";
  if (input.duration > MAX_DURATION_SECONDS) return "The duration can be at most 10 years.";
  if (input.cliff > input.duration) return "The cliff cannot be longer than the duration.";
  return null;
}

export type ScheduleFacts = {
  funder: string;
  beneficiary: string;
  pending: string | null;
  status: Status;
  start: bigint;
  cliff: bigint;
  duration: bigint;
  total: bigint;
  claimed: bigint;
  claimable: bigint;
  // What the connected account can claim itself (claimable_for). After a
  // reassignment the former beneficiary keeps what vested before it, so this
  // can be above 0 for an account that is no longer the beneficiary.
  yours: bigint;
  revokedVested: bigint | null;
};

// The contract's vested_amount: nothing before the cliff, then a linear ramp
// from the cliff to the end, frozen at revocation.
export function vestedAt(facts: ScheduleFacts, now: bigint): bigint {
  if (facts.revokedVested !== null) return facts.revokedVested;
  const cliffAt = facts.start + facts.cliff;
  const endAt = facts.start + facts.duration;
  if (now < cliffAt) return BigInt(0);
  if (now >= endAt || endAt === cliffAt) return facts.total;
  return (facts.total * (now - cliffAt)) / (endAt - cliffAt);
}

export function percent(part: bigint, whole: bigint): number {
  if (whole <= BigInt(0)) return 0;
  return Number((part * BigInt(10_000)) / whole) / 100;
}

export type Action = "claim" | "revoke" | "refund" | "propose" | "cancel" | "accept";

export function actionsFor(facts: ScheduleFacts, account: string | null): Action[] {
  if (!account) return [];
  const actions: Action[] = [];
  const open = facts.status === "Locked" || facts.status === "Vesting";
  if (facts.yours > BigInt(0)) actions.push("claim");
  if (account === facts.funder) {
    if (open) actions.push("revoke");
    if (facts.status === "Revoked") actions.push("refund");
    if (open && facts.pending === null) actions.push("propose");
    if (facts.pending !== null) actions.push("cancel");
  }
  if (facts.pending !== null && account === facts.pending && open) actions.push("accept");
  return actions;
}
