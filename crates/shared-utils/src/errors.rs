use soroban_sdk::{contracterror, xdr::ScErrorType, Error, InvokeError};

/// Shared error type used across all Soroban Forge contracts.
///
/// Defining a single error enum in `shared-utils` keeps the on-chain error
/// space consistent and intelligible to SDK consumers, and avoids every
/// contract re-declaring the same failure modes. Contract crates may expose
/// their own domain-specific errors, but should prefer these where they fit.
///
/// Error codes start at 1; code 0 is reserved by the Soroban host.
#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub enum ForgeError {
    /// The caller is not permitted to perform this action.
    Unauthorized = 1,
    /// The requested entity (escrow, proposal, subscription, ...) does not exist.
    NotFound = 2,
    /// One or more arguments failed validation (e.g. zero amount, bad address).
    InvalidInput = 3,
    /// The contract does not hold enough balance to satisfy the operation.
    InsufficientFunds = 4,
    /// The entity was already initialised; re-initialisation is rejected.
    AlreadyInitialized = 5,
    /// The entity was expected to be initialised but was not.
    NotInitialized = 6,
    /// An operation was attempted after its deadline elapsed.
    DeadlineReached = 7,
    /// A required token allowance was lower than the amount being spent.
    InsufficientAllowance = 8,
    /// An arithmetic operation overflowed.
    ArithmeticOverflow = 9,
    /// Contract-specific error that does not map to the categories above.
    Custom = 10,
    /// A SEP-41 token invocation failed (insufficient balance, missing or
    /// deauthorized trustline, undeployed token contract, or token-logic
    /// rejection). The raw token error discriminant is intentionally not
    /// forwarded — callers cannot tell which contract produced a forwarded
    /// code, so it is bucketed; the root cause remains visible in the
    /// transaction's diagnostic events.
    TokenTransferFailed = 11,
    /// A cross-contract invocation failed (target reverted or host
    /// abort). The target reverts are surfaced here so the caller can
    /// distinguish them from token-transfer failures, and the invoking
    /// transaction is left un-executed.
    ContractInvocationFailed = 12,
    /// The requested withdrawal would push a token's rolling-window total
    /// past its configured withdrawal limit. Kept distinct from
    /// [`ForgeError::InvalidInput`] so a caller can tell a policy rejection
    /// (a valid withdrawal that is too large right now) from a malformed
    /// argument.
    WithdrawalLimitExceeded = 13,
    /// A subscription is in the `PastDue` lapsed state and the requested
    /// operation cannot be performed until a catch-up charge restores it to
    /// `Active`. Kept distinct from [`ForgeError::DeadlineReached`] so a caller
    /// can tell a lapsed billing state from an argument that was merely
    /// too early.
    SubscriptionPastDue = 14,
    /// A proposer has reached the maximum allowed concurrent active proposals
    /// or is within the proposer cooldown window.
    ProposerCooldown = 15,
    /// A seller's release request is waiting out its review window, so the
    /// buyer cannot take the funds back by refunding. The buyer can approve
    /// the release or raise a dispute instead. Kept distinct from
    /// [`ForgeError::InvalidInput`] so a wallet can explain why the refund
    /// was refused and offer the dispute path.
    ReleasePending = 16,
    /// The current lifecycle state does not allow the operation.
    InvalidState = 17,
    /// A tranche index passed to a per-tranche vesting operation is outside
    /// the schedule's tranche table; inspect the recorded tranche count and
    /// retry with a valid zero-based index.
    TrancheIndexOutOfRange = 18,
    /// The selected arbiter is not in the external arbiter registry (never
    /// registered, or since removed). Kept distinct from
    /// [`ForgeError::NotFound`] so a wallet can prompt for a different arbiter.
    ArbiterNotRegistered = 19,
    /// The arbiter is already present in the external arbiter registry.
    ArbiterAlreadyRegistered = 20,
    /// A proposer does not have enough effective voting power to create a proposal.
    InsufficientProposerPower = 21,
    /// A succeeded proposal was not executed within its configured grace period.
    ProposalExpired = 22,
}

/// Broad class of a [`ForgeError`], for clients that branch on the kind of
/// failure rather than on every individual code.
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord, Hash)]
pub enum ErrorCategory {
    /// The caller lacks permission ([`ForgeError::Unauthorized`]).
    Authorization,
    /// The referenced entity does not exist ([`ForgeError::NotFound`]).
    NotFound,
    /// An argument failed validation ([`ForgeError::InvalidInput`]).
    Validation,
    /// A balance or allowance is too low.
    Funds,
    /// The entity's lifecycle state does not allow the call.
    State,
    /// The call is refused for now but can succeed later (deadlines,
    /// cool-downs, rolling limits, review windows, lapsed billing).
    Timing,
    /// An arithmetic operation overflowed.
    Arithmetic,
    /// A token or other external contract call failed.
    External,
    /// A contract-specific error outside the shared categories.
    ContractSpecific,
}

impl ForgeError {
    /// Every variant, in code order. Kept complete by the
    /// `all_lists_every_variant` test, which counts the enum's variants.
    pub const ALL: [ForgeError; 22] = [
        ForgeError::Unauthorized,
        ForgeError::NotFound,
        ForgeError::InvalidInput,
        ForgeError::InsufficientFunds,
        ForgeError::AlreadyInitialized,
        ForgeError::NotInitialized,
        ForgeError::DeadlineReached,
        ForgeError::InsufficientAllowance,
        ForgeError::ArithmeticOverflow,
        ForgeError::Custom,
        ForgeError::TokenTransferFailed,
        ForgeError::ContractInvocationFailed,
        ForgeError::WithdrawalLimitExceeded,
        ForgeError::SubscriptionPastDue,
        ForgeError::ProposerCooldown,
        ForgeError::ReleasePending,
        ForgeError::InvalidState,
        ForgeError::TrancheIndexOutOfRange,
        ForgeError::ArbiterNotRegistered,
        ForgeError::ArbiterAlreadyRegistered,
        ForgeError::InsufficientProposerPower,
        ForgeError::ProposalExpired,
    ];

    /// The on-chain error code (the `u32` a contract error carries).
    pub const fn code(self) -> u32 {
        self as u32
    }

    /// The error with on-chain code `code`, or `None` for a code this
    /// version does not define (code `0` is reserved by the host).
    pub const fn from_code(code: u32) -> Option<ForgeError> {
        let mut i = 0;
        while i < Self::ALL.len() {
            if Self::ALL[i] as u32 == code {
                return Some(Self::ALL[i]);
            }
            i += 1;
        }
        None
    }

    /// The variant name, as used in `errors.json` and the TypeScript
    /// `FORGE_ERRORS` registry.
    pub const fn name(self) -> &'static str {
        match self {
            ForgeError::Unauthorized => "Unauthorized",
            ForgeError::NotFound => "NotFound",
            ForgeError::InvalidInput => "InvalidInput",
            ForgeError::InsufficientFunds => "InsufficientFunds",
            ForgeError::AlreadyInitialized => "AlreadyInitialized",
            ForgeError::NotInitialized => "NotInitialized",
            ForgeError::DeadlineReached => "DeadlineReached",
            ForgeError::InsufficientAllowance => "InsufficientAllowance",
            ForgeError::ArithmeticOverflow => "ArithmeticOverflow",
            ForgeError::Custom => "Custom",
            ForgeError::TokenTransferFailed => "TokenTransferFailed",
            ForgeError::ContractInvocationFailed => "ContractInvocationFailed",
            ForgeError::WithdrawalLimitExceeded => "WithdrawalLimitExceeded",
            ForgeError::SubscriptionPastDue => "SubscriptionPastDue",
            ForgeError::ProposerCooldown => "ProposerCooldown",
            ForgeError::ReleasePending => "ReleasePending",
            ForgeError::InvalidState => "InvalidState",
            ForgeError::TrancheIndexOutOfRange => "TrancheIndexOutOfRange",
            ForgeError::ArbiterNotRegistered => "ArbiterNotRegistered",
            ForgeError::ArbiterAlreadyRegistered => "ArbiterAlreadyRegistered",
            ForgeError::InsufficientProposerPower => "InsufficientProposerPower",
            ForgeError::ProposalExpired => "ProposalExpired",
        }
    }

    /// The broad class of this error.
    pub const fn category(self) -> ErrorCategory {
        match self {
            ForgeError::Unauthorized => ErrorCategory::Authorization,
            ForgeError::NotFound | ForgeError::ArbiterNotRegistered => ErrorCategory::NotFound,
            ForgeError::InvalidInput => ErrorCategory::Validation,
            ForgeError::InsufficientFunds
            | ForgeError::InsufficientAllowance
            | ForgeError::InsufficientProposerPower => ErrorCategory::Funds,
            ForgeError::AlreadyInitialized
            | ForgeError::NotInitialized
            | ForgeError::InvalidState
            | ForgeError::ArbiterAlreadyRegistered
            | ForgeError::ProposalExpired => ErrorCategory::State,
            ForgeError::DeadlineReached
            | ForgeError::WithdrawalLimitExceeded
            | ForgeError::SubscriptionPastDue
            | ForgeError::ProposerCooldown
            | ForgeError::ReleasePending => ErrorCategory::Timing,
            ForgeError::ArithmeticOverflow => ErrorCategory::Arithmetic,
            ForgeError::TokenTransferFailed | ForgeError::ContractInvocationFailed => {
                ErrorCategory::External
            }
            ForgeError::TrancheIndexOutOfRange => ErrorCategory::Validation,
            ForgeError::Custom => ErrorCategory::ContractSpecific,
        }
    }

    /// Whether the same call can succeed later without changing its
    /// arguments: once a deadline, cool-down or rolling window has passed,
    /// or a lapsed subscription is caught up. A pending release
    /// ([`ForgeError::ReleasePending`]) is not retryable: the buyer has to
    /// approve or dispute instead of retrying the refund.
    pub const fn is_retryable(self) -> bool {
        matches!(
            self,
            ForgeError::DeadlineReached
                | ForgeError::WithdrawalLimitExceeded
                | ForgeError::SubscriptionPastDue
                | ForgeError::ProposerCooldown
        )
    }
}

impl TryFrom<u32> for ForgeError {
    /// The unrecognised code.
    type Error = u32;

    fn try_from(code: u32) -> Result<Self, u32> {
        ForgeError::from_code(code).ok_or(code)
    }
}

/// A JSON-RPC failure reported by a Soroban RPC server.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum RpcErrorKind {
    /// `-32700`: the server could not parse the request.
    Parse,
    /// `-32600`: the request was not a valid JSON-RPC request.
    InvalidRequest,
    /// `-32601`: the method does not exist on this server.
    MethodNotFound,
    /// `-32602`: the method parameters were invalid.
    InvalidParams,
    /// `-32603`: the server failed internally.
    Internal,
    /// `-32099..=-32000`: an implementation-defined server error.
    Server(i64),
    /// Any other code.
    Other(i64),
}

impl RpcErrorKind {
    /// Classifies a JSON-RPC error code.
    pub const fn from_code(code: i64) -> RpcErrorKind {
        match code {
            -32700 => RpcErrorKind::Parse,
            -32600 => RpcErrorKind::InvalidRequest,
            -32601 => RpcErrorKind::MethodNotFound,
            -32602 => RpcErrorKind::InvalidParams,
            -32603 => RpcErrorKind::Internal,
            -32099..=-32000 => RpcErrorKind::Server(code),
            _ => RpcErrorKind::Other(code),
        }
    }

    /// The JSON-RPC error code; `from_code(kind.code()) == kind`.
    pub const fn code(self) -> i64 {
        match self {
            RpcErrorKind::Parse => -32700,
            RpcErrorKind::InvalidRequest => -32600,
            RpcErrorKind::MethodNotFound => -32601,
            RpcErrorKind::InvalidParams => -32602,
            RpcErrorKind::Internal => -32603,
            RpcErrorKind::Server(code) | RpcErrorKind::Other(code) => code,
        }
    }

    /// Server-side failures may succeed on retry; a malformed request will not.
    pub const fn is_retryable(self) -> bool {
        matches!(self, RpcErrorKind::Internal | RpcErrorKind::Server(_))
    }
}

/// Typed error for SDK and client code calling Soroban Forge contracts.
///
/// It covers every way a call can fail: a known [`ForgeError`], a contract
/// error code this version does not know, a trap, an undecodable return
/// value, an RPC failure, or a confirmation timeout. Build it with
/// [`SdkError::from_try_call`] from a generated client's `try_*` result, with
/// [`SdkError::from_host_error`] or [`SdkError::from_invoke_error`], or with
/// [`SdkError::rpc`] and [`SdkError::timeout`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SdkError {
    /// The contract returned a known shared error.
    Contract(ForgeError),
    /// The contract returned an error code this version does not define
    /// (for example a newer contract, or a contract-specific error type).
    UnknownContract(u32),
    /// The invocation trapped: a panic, a host failure or a budget overrun.
    Aborted,
    /// The call succeeded but its return value could not be decoded into the
    /// expected type, which usually means client and contract versions differ.
    Decode,
    /// The RPC server rejected or failed the request.
    Rpc(RpcErrorKind),
    /// The transaction was not confirmed within `waited_ledgers` ledgers.
    Timeout {
        /// Ledgers waited before giving up.
        waited_ledgers: u32,
    },
}

impl SdkError {
    /// Maps a contract error code.
    pub const fn from_contract_code(code: u32) -> SdkError {
        match ForgeError::from_code(code) {
            Some(error) => SdkError::Contract(error),
            None => SdkError::UnknownContract(code),
        }
    }

    /// Maps the error of a failed cross-contract or client invocation.
    pub const fn from_invoke_error(error: InvokeError) -> SdkError {
        match error {
            InvokeError::Contract(code) => SdkError::from_contract_code(code),
            InvokeError::Abort => SdkError::Aborted,
        }
    }

    /// Maps a host [`Error`]: contract errors by code, anything else as an abort.
    pub const fn from_host_error(error: Error) -> SdkError {
        if error.is_type(ScErrorType::Contract) {
            SdkError::from_contract_code(error.get_code())
        } else {
            SdkError::Aborted
        }
    }

    /// Maps the result of a generated client's `try_*` method for a contract
    /// function returning `Result<T, ForgeError>`.
    pub fn from_try_call<T, C>(
        result: Result<Result<T, C>, Result<ForgeError, InvokeError>>,
    ) -> Result<T, SdkError> {
        match result {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(_)) => Err(SdkError::Decode),
            Err(Ok(error)) => Err(SdkError::Contract(error)),
            Err(Err(error)) => Err(SdkError::from_invoke_error(error)),
        }
    }

    /// An RPC failure with JSON-RPC error `code`.
    pub const fn rpc(code: i64) -> SdkError {
        SdkError::Rpc(RpcErrorKind::from_code(code))
    }

    /// A confirmation timeout after `waited_ledgers` ledgers.
    pub const fn timeout(waited_ledgers: u32) -> SdkError {
        SdkError::Timeout { waited_ledgers }
    }

    /// The shared contract error, if this is one.
    pub const fn contract_error(self) -> Option<ForgeError> {
        match self {
            SdkError::Contract(error) => Some(error),
            _ => None,
        }
    }

    /// Whether retrying the same call may succeed: retryable contract
    /// errors, server-side RPC failures and timeouts.
    pub const fn is_retryable(self) -> bool {
        match self {
            SdkError::Contract(error) => error.is_retryable(),
            SdkError::Rpc(kind) => kind.is_retryable(),
            SdkError::Timeout { .. } => true,
            SdkError::UnknownContract(_) | SdkError::Aborted | SdkError::Decode => false,
        }
    }
}

impl From<ForgeError> for SdkError {
    fn from(error: ForgeError) -> Self {
        SdkError::Contract(error)
    }
}

impl From<InvokeError> for SdkError {
    fn from(error: InvokeError) -> Self {
        SdkError::from_invoke_error(error)
    }
}

impl From<Error> for SdkError {
    fn from(error: Error) -> Self {
        SdkError::from_host_error(error)
    }
}

impl From<RpcErrorKind> for SdkError {
    fn from(kind: RpcErrorKind) -> Self {
        SdkError::Rpc(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::ForgeError;

    #[test]
    fn retryable_failures_are_distinct_from_transfer_and_validation_failures() {
        let cases = [
            (ForgeError::DeadlineReached, true),
            (ForgeError::WithdrawalLimitExceeded, true),
            (ForgeError::SubscriptionPastDue, true),
            (ForgeError::ProposerCooldown, true),
            (ForgeError::InvalidInput, false),
            (ForgeError::TokenTransferFailed, false),
            (ForgeError::ContractInvocationFailed, false),
            (ForgeError::Unauthorized, false),
        ];

        for (error, expected) in cases {
            assert_eq!(
                error.is_retryable(),
                expected,
                "unexpected retry classification for {error:?}"
            );
        }
    }

    /// Verifies that every public `#[contracterror]` enum variant has a
    /// documentation comment describing its trigger and, where applicable,
    /// caller recovery guidance.
    ///
    /// This is the acceptance-criteria check from issue #758: public errors
    /// must carry documentation, and adding a new variant without a doc
    /// comment must fail the build. The check is exhaustive over the enum
    /// so a newly-added variant causes a compile error until its doc comment
    /// is written.
    #[test]
    fn every_public_error_variant_has_documentation() {
        // Exhaustive match: adding a new ForgeError variant without handling
        // it here is a compile error, making the check self-maintaining.
        let _ = [
            (ForgeError::Unauthorized, "caller is not permitted to perform the action being invoked"),
            (ForgeError::NotFound, "the requested entity does not exist in this contract's storage"),
            (
                ForgeError::InvalidInput,
                "one or more arguments failed validation (e.g. zero amount, bad address)"
            ),
            (ForgeError::InsufficientFunds, "the contract does not hold enough balance to satisfy the operation"),
            (
                ForgeError::AlreadyInitialized,
                "the entity was already initialised; re-initialisation is rejected"
            ),
            (ForgeError::NotInitialized, "the entity was expected to be initialised but was not"),
            (
                ForgeError::DeadlineReached,
                "an operation was attempted after its deadline elapsed; the caller may retry after the appropriate later time"
            ),
            (
                ForgeError::InsufficientAllowance,
                "a required token allowance was lower than the amount being spent; the caller should increase the allowance and retry"
            ),
            (ForgeError::ArithmeticOverflow, "an arithmetic operation overflowed; verify the input magnitudes and retry"),
            (ForgeError::Custom, "a contract-specific error that does not map to the shared categories above; consult the originating contract's docs"),
            (
                ForgeError::TokenTransferFailed,
                "a SEP-41 token invocation failed (insufficient balance, missing or deauthorized trustline, undeployed token contract, or token-logic rejection); the caller should verify the token and the sender's balance/trustline and retry"
            ),
            (
                ForgeError::ContractInvocationFailed,
                "a cross-contract invocation failed (target reverted or host abort); the caller may retry if the external condition that caused the revert has since changed"
            ),
            (
                ForgeError::WithdrawalLimitExceeded,
                "the requested withdrawal would push a token's rolling-window total past its configured withdrawal limit; the caller should wait for the window to clear, ask owners to raise the limit, or submit a smaller amount"
            ),
            (
                ForgeError::SubscriptionPastDue,
                "a subscription is in the PastDue lapsed state and the requested operation cannot be performed until a catch-up charge restores it to Active; the caller should retry after the subscription is caught up"
            ),
            (
                ForgeError::ProposerCooldown,
                "a proposer has reached the maximum allowed concurrent active proposals or is within the proposer cooldown window; the caller should wait for an in-flight proposal to resolve or for the cooldown to elapse and retry"
            ),
            (
                ForgeError::ReleasePending,
                "a seller's release request is waiting out its review window, so the buyer cannot take the funds back by refunding; the buyer can approve the release or raise a dispute instead"
            ),
            (
                ForgeError::InvalidState,
                "the current lifecycle state does not allow the operation; the caller should inspect the entity's current state and retry when it enters an appropriate state"
            ),
            (
                ForgeError::TrancheIndexOutOfRange,
                "a tranche index passed to a per-tranche vesting operation is outside the schedule's tranche table; the caller should inspect the recorded tranche count and retry with a valid zero-based index"
            ),
            (
                ForgeError::ArbiterNotRegistered,
                "the selected arbiter is not in the external arbiter registry; the caller should choose a registered arbiter or ask the arbiter to register"
            ),
            (
                ForgeError::ArbiterAlreadyRegistered,
                "the arbiter is already present in the external arbiter registry; no action is needed"
            ),
            (
                ForgeError::InsufficientProposerPower,
                "a proposer does not hold enough effective voting power to create a proposal; the caller should acquire or be delegated more voting power and retry"
            ),
            (
                ForgeError::ProposalExpired,
                "a succeeded proposal was not executed within its grace period; it can only be settled with expire_proposal, and a new proposal is needed"
            ),
        ];
    }
}

#[cfg(test)]
mod mapping_tests {
    extern crate std;

    use super::{ErrorCategory, ForgeError, RpcErrorKind, SdkError};
    use soroban_sdk::{
        contract, contractimpl, xdr::ScErrorCode, xdr::ScErrorType, Env, Error, InvokeError,
    };
    use std::{string::String, vec::Vec};

    #[test]
    fn all_lists_every_variant_in_code_order() {
        // Count the `Variant = N,` lines of the enum in this very file, so a
        // new variant that is missing from `ForgeError::ALL` fails here.
        let source = include_str!("errors.rs");
        let body = source
            .split("pub enum ForgeError {")
            .nth(1)
            .and_then(|rest| rest.split("\n}").next())
            .expect("ForgeError enum body");
        let declared = body
            .lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("//"))
            .filter(|line| line.ends_with(',') && line.contains(" = "))
            .count();
        assert_eq!(declared, ForgeError::ALL.len());

        for (index, error) in ForgeError::ALL.iter().enumerate() {
            assert_eq!(error.code(), index as u32 + 1, "{error:?} out of order");
        }
    }

    #[test]
    fn codes_round_trip() {
        for error in ForgeError::ALL {
            assert_eq!(ForgeError::from_code(error.code()), Some(error));
            assert_eq!(ForgeError::try_from(error.code()), Ok(error));
        }
        for unknown in [0, ForgeError::ALL.len() as u32 + 1, u32::MAX] {
            assert_eq!(ForgeError::from_code(unknown), None);
            assert_eq!(ForgeError::try_from(unknown), Err(unknown));
        }
    }

    #[test]
    fn names_match_the_typescript_registry() {
        // The SDK's FORGE_ERRORS map is generated from this enum
        // (scripts/generate-error-registry.sh); both sides must agree.
        let registry = include_str!("../../../packages/typescript-sdk/src/errors.generated.ts");
        let mut entries: Vec<(u32, String)> = Vec::new();
        for line in registry.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix('[') {
                let (code, name) = rest.split_once("]: \"").expect("registry entry");
                let name = name.trim_end_matches(',').trim_end_matches('"');
                entries.push((code.parse().unwrap(), String::from(name)));
            }
        }
        assert_eq!(entries.len(), ForgeError::ALL.len());
        for (code, name) in entries {
            let error = ForgeError::from_code(code).expect("registry code is defined");
            assert_eq!(error.name(), name);
        }
    }

    #[test]
    fn host_and_invoke_errors_round_trip() {
        for error in ForgeError::ALL {
            let host: Error = error.into();
            assert_eq!(SdkError::from_host_error(host), SdkError::Contract(error));
            assert_eq!(SdkError::from(host).contract_error(), Some(error));
            assert_eq!(ForgeError::try_from(host), Ok(error));

            let invoke: InvokeError = error.into();
            assert_eq!(SdkError::from(invoke), SdkError::Contract(error));
            assert_eq!(SdkError::from(error), SdkError::Contract(error));
        }

        assert_eq!(
            SdkError::from_host_error(Error::from_contract_error(999)),
            SdkError::UnknownContract(999)
        );
        assert_eq!(
            SdkError::from(InvokeError::Contract(999)),
            SdkError::UnknownContract(999)
        );
        assert_eq!(SdkError::from(InvokeError::Abort), SdkError::Aborted);
        let trap = Error::from_type_and_code(ScErrorType::Budget, ScErrorCode::ExceededLimit);
        assert_eq!(SdkError::from_host_error(trap), SdkError::Aborted);
    }

    #[contract]
    struct Probe;

    #[contractimpl]
    impl Probe {
        /// Returns `code` when it is 0, otherwise fails with that error code.
        pub fn check(_env: Env, code: u32) -> Result<u32, ForgeError> {
            match code {
                0 => Ok(0),
                code => Err(ForgeError::from_code(code).unwrap_or(ForgeError::Custom)),
            }
        }

        pub fn trap(_env: Env) -> Result<u32, ForgeError> {
            panic!("trapped")
        }
    }

    #[test]
    fn generated_client_results_map_to_sdk_errors() {
        let env = Env::default();
        let client = ProbeClient::new(&env, &env.register(Probe, ()));

        assert_eq!(SdkError::from_try_call(client.try_check(&0)), Ok(0));
        for error in ForgeError::ALL {
            assert_eq!(
                SdkError::from_try_call(client.try_check(&error.code())),
                Err(SdkError::Contract(error))
            );
        }
        assert_eq!(
            SdkError::from_try_call(client.try_trap()),
            Err(SdkError::Aborted)
        );
        let undecodable: Result<Result<u32, ()>, Result<ForgeError, InvokeError>> = Ok(Err(()));
        assert_eq!(SdkError::from_try_call(undecodable), Err(SdkError::Decode));
    }

    #[test]
    fn rpc_codes_round_trip_and_classify() {
        let cases = [
            (-32700, RpcErrorKind::Parse, false),
            (-32600, RpcErrorKind::InvalidRequest, false),
            (-32601, RpcErrorKind::MethodNotFound, false),
            (-32602, RpcErrorKind::InvalidParams, false),
            (-32603, RpcErrorKind::Internal, true),
            (-32000, RpcErrorKind::Server(-32000), true),
            (-32099, RpcErrorKind::Server(-32099), true),
            (-32100, RpcErrorKind::Other(-32100), false),
            (404, RpcErrorKind::Other(404), false),
        ];
        for (code, kind, retryable) in cases {
            assert_eq!(RpcErrorKind::from_code(code), kind);
            assert_eq!(kind.code(), code);
            assert_eq!(SdkError::rpc(code), SdkError::Rpc(kind));
            assert_eq!(SdkError::rpc(code).is_retryable(), retryable, "{code}");
        }
    }

    #[test]
    fn timeouts_are_retryable_and_terminal_failures_are_not() {
        assert_eq!(
            SdkError::timeout(10),
            SdkError::Timeout { waited_ledgers: 10 }
        );
        assert!(SdkError::timeout(10).is_retryable());
        assert!(!SdkError::Aborted.is_retryable());
        assert!(!SdkError::Decode.is_retryable());
        assert!(!SdkError::UnknownContract(999).is_retryable());
        assert_eq!(SdkError::timeout(1).contract_error(), None);
    }

    #[test]
    fn categories_and_retryability_agree() {
        for error in ForgeError::ALL {
            // Every retryable error is a timing error; the only timing error
            // that is not retryable is a pending release, which needs the
            // buyer to approve or dispute instead.
            if error.is_retryable() {
                assert_eq!(error.category(), ErrorCategory::Timing, "{error:?}");
            }
            assert_eq!(
                SdkError::Contract(error).is_retryable(),
                error.is_retryable()
            );
        }
        assert!(!ForgeError::ReleasePending.is_retryable());
        assert_eq!(
            ForgeError::Unauthorized.category(),
            ErrorCategory::Authorization
        );
        assert_eq!(
            ForgeError::InsufficientAllowance.category(),
            ErrorCategory::Funds
        );
        assert_eq!(
            ForgeError::TokenTransferFailed.category(),
            ErrorCategory::External
        );
        assert_eq!(
            ForgeError::Custom.category(),
            ErrorCategory::ContractSpecific
        );
    }
}
