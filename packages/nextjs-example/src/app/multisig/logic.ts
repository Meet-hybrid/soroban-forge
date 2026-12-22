// Pure helpers for the multi-sig page: parsing the owner list and deciding
// which actions an account may take on a wallet transaction. No SDK imports,
// so they run under `node --test` without a bundler.

export function isAccount(value: string): boolean {
  return /^G[A-Z2-7]{55}$/.test(value.trim());
}

export function isContract(value: string): boolean {
  return /^C[A-Z2-7]{55}$/.test(value.trim());
}

// Owners are typed one per line (commas and spaces also work).
export function parseOwners(text: string): string[] {
  return text
    .split(/[\s,]+/)
    .map((owner) => owner.trim())
    .filter(Boolean);
}

// The first problem with a new wallet, or null when initialize should accept
// it. Same rules as the contract: at least one owner, no duplicates, and
// 1 <= threshold <= owners.
export function walletProblem(owners: string[], threshold: number): string | null {
  if (owners.length === 0) return "Add at least one owner.";
  const bad = owners.find((owner) => !isAccount(owner));
  if (bad) return `"${bad}" is not a Stellar account address (G…).`;
  if (new Set(owners).size !== owners.length) return "Each owner can be listed only once.";
  if (!Number.isInteger(threshold) || threshold < 1) return "The threshold must be at least 1.";
  if (threshold > owners.length) return "The threshold cannot be more than the number of owners.";
  return null;
}

export type TxStatus = "Pending" | "Executed" | "Rejected" | "Expired" | "Cancelled";

export type TxFacts = {
  submitter: string;
  status: TxStatus;
  confirmations: string[];
  rejections: string[];
};

export type TxAction = "confirm" | "reject" | "cancel" | "execute";

// Mirrors the contract: owners confirm or reject a pending tx once each, one
// rejection stops it for good, only the submitter cancels, and anyone may
// execute once the threshold is met with no rejection.
export function txActions(
  tx: TxFacts,
  account: string | null,
  owners: string[],
  threshold: number,
): TxAction[] {
  if (!account || tx.status !== "Pending") return [];
  const actions: TxAction[] = [];
  const voted = tx.confirmations.includes(account) || tx.rejections.includes(account);
  if (owners.includes(account) && !voted) actions.push("confirm", "reject");
  if (tx.rejections.length === 0 && tx.confirmations.length >= threshold) actions.push("execute");
  if (account === tx.submitter) actions.push("cancel");
  return actions;
}
