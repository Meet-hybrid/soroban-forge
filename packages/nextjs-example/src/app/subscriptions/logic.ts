// Pure helpers for the subscriptions page: form checks, when the next charge
// is due, and which actions the connected account may take. No SDK imports,
// so they run under `node --test` without a bundler.

export type Status = "Active" | "Cancelled" | "PastDue" | "Paused";

export function isAccount(value: string): boolean {
  return /^G[A-Z2-7]{55}$/.test(value.trim());
}

// The first problem with a new subscription, or null when it is fine.
// A prepayment is required: in pull mode each charge moves the subscriber's
// tokens directly, so it needs the subscriber's signature as well as the
// provider's, and a provider charging alone fails.
export function createProblem(input: {
  provider: string;
  amount: bigint;
  period: bigint;
  prepay: bigint;
}): string | null {
  if (!isAccount(input.provider)) return "The provider must be a Stellar account address (G…).";
  if (input.amount <= BigInt(0)) return "The amount per period must be more than 0.";
  if (input.period <= BigInt(0)) return "The period must be more than 0.";
  if (input.prepay < input.amount) return "Prepay at least one period, so the first charge can be paid.";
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

export type Action = "charge" | "deposit" | "withdraw" | "pause" | "resume" | "cancel" | "providerCancel";

export function actionsFor(facts: SubscriptionFacts, account: string | null, now: bigint): Action[] {
  if (!account || facts.status === "Cancelled") return [];
  const actions: Action[] = [];
  if (account === facts.provider && facts.status !== "Paused" && now >= nextDue(facts)) actions.push("charge");
  if (account === facts.subscriber) {
    actions.push("deposit");
    if ((facts.prepaid ?? BigInt(0)) > BigInt(0)) actions.push("withdraw");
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
