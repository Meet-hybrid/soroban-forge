  /**
   * Construct and simulate a revise_vote_abstain transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Revise a for/against vote to abstain. The recorded weight moves from
   * the for/against tally into abstain, which remains participation-only.
   */
  revise_vote_abstain: ({proposal_id, voter}: {proposal_id: u64, voter: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_proposals_batch transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Look up up to [`MAX_BATCH_PROPOSAL_LOOKUP`] proposals by ID in the order given.
   * Missing IDs yield [`ProposalLookupResult::Missing`] instead of failing the call.
   */
  get_proposals_batch: ({proposal_ids}: {proposal_ids: Array<u64>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<ProposalLookupResult>>>>