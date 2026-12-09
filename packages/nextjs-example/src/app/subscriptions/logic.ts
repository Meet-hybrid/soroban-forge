// Pure helpers for the subscriptions page: form checks, when the next charge
// is due, and which actions the connected account may take. No SDK imports,
// so they run under `node --test` without a bundler.

export type Status = "Active" | "Cancelled" | "PastDue" | "Paused";

export function isAccount(value: string): boolean {
  return /^G[A-Z2-7]{55}$/.test(value.trim());
}

// How the subscriber pays. Prepaid: a balance deposited into the contract.
// Pull: charged from the subscriber's account, under the spending cap (token
// allowance) they grant the contract.
export type PayMode = "prepaid" | "pull";

// The first problem with a new subscription, or null when it is fine.
// `upfront` is the prepayment, or in pull mode the spending cap; either has to
// cover at least the first charge.
export function createProblem(input: {
  provider: string;
  amount: bigint;
  period: bigint;
  mode: PayMode;
  upfront: bigint;
}): string | null {
  if (!isAccount(input.provider)) return "The provider must be a Stellar account address (G…).";
  if (input.amount <= BigInt(0)) return "The amount per period must be more than 0.";
  if (input.period <= BigInt(0)) return "The period must be more than 0.";
  if (input.upfront < input.amount) {
    return input.mode === "prepaid"
      ? "Prepay at least one period, so the first charge can be paid."
      : "Set a spending cap of at least one period's amount, so the first charge can be paid.";
  }
  return null;
}

export type SubscriptionFacts = {
  subscriber: string;
  provider: string;
  status: Status;
  amount: bigint;
  period: bigint;
  lastCharged: bigint;
  prepaid: bigint | null;
};

// charge bills the period that ends at last_charged + period.
export function nextDue(facts: SubscriptionFacts): bigint {
  return facts.lastCharged + facts.period;
}

export type Action =
  | "charge"
  | "deposit"
  | "withdraw"
  | "setCap"
  | "pause"
  | "resume"
  | "cancel"
  | "providerCancel";

// Pull mode: no deposit was ever made, so charges come from the subscriber's
// account under the allowance.
export function isPull(facts: SubscriptionFacts): boolean {
  return facts.prepaid === null;
}

export function actionsFor(facts: SubscriptionFacts, account: string | null, now: bigint): Action[] {
  if (!account || facts.status === "Cancelled") return [];
  const actions: Action[] = [];
  if (account === facts.provider && facts.status !== "Paused" && now >= nextDue(facts)) actions.push("charge");
  if (account === facts.subscriber) {
    if (isPull(facts)) {
      actions.push("setCap");
    } else {
      actions.push("deposit");
      if ((facts.prepaid ?? BigInt(0)) > BigInt(0)) actions.push("withdraw");
    }
    if (facts.status === "Active") actions.push("pause");
    if (facts.status === "Paused") actions.push("resume");
    actions.push("cancel");
  } else if (account === facts.provider) {
    actions.push("providerCancel");
  }
  return actions;
}

// "30 seconds", "2 hours", "1 day": the largest unit that divides evenly.
export function describePeriod(seconds: bigint): string {
  const units: [string, bigint][] = [
    ["day", BigInt(86_400)],
    ["hour", BigInt(3_600)],
    ["minute", BigInt(60)],
  ];
  for (const [name, size] of units) {
    if (seconds >= size && seconds % size === BigInt(0)) {
      const n = seconds / size;
      return `${n} ${name}${n === BigInt(1) ? "" : "s"}`;
    }
  }
  return `${seconds} second${seconds === BigInt(1) ? "" : "s"}`;
}

// Why the next pull-mode charge would fail, or null. `allowance` is what the
// subscriber still lets the contract spend; it is shared by all of their
// pull subscriptions here, so this is a lower bound on trouble, not a promise.
export function capProblem(facts: SubscriptionFacts, allowance: bigint): string | null {
  if (!isPull(facts) || facts.status === "Cancelled") return null;
  if (allowance === BigInt(0)) return "No spending cap is set, so the provider's next charge will fail.";
  if (allowance < facts.amount) return "The spending cap left is less than one period, so the next charge will fail.";
  return null;
}
