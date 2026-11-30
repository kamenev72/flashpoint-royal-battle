/** One Battle packet of the SDK's operation path: a legacy message with the compute-unit limit and
 * price, compiled and admitted by `prepareOperation`. Internal to the Battle chain client: player
 * (`operations.ts`) and keeper (`keeper.ts`) operations build their instructions and call this. */
import {
  address, appendTransactionMessageInstructions, blockhash as parseBlockhash, compileTransaction,
  createTransactionMessage, setTransactionMessageComputeUnitLimit, setTransactionMessageComputeUnitPrice,
  setTransactionMessageFeePayer, setTransactionMessageLifetimeUsingBlockhash, type Instruction,
} from '@solana/kit';
import { prepareOperation, type PreparedOperation } from '../../transaction.js';
import type { AdmittedBattleChain } from './admission.js';

export type BattleOperationContext = Readonly<{
  chain: AdmittedBattleChain; payer: string; reviewFingerprint: string;
  blockhash: string; lastValidBlockHeight: bigint; computeUnitPriceMicroLamports: bigint;
}>;

export async function prepareBattlePacket(ctx: BattleOperationContext, instructions: readonly Instruction[], limit: number): Promise<PreparedOperation> {
  const payer = address(ctx.payer);
  const message = setTransactionMessageLifetimeUsingBlockhash(
    { blockhash: parseBlockhash(ctx.blockhash), lastValidBlockHeight: ctx.lastValidBlockHeight },
    setTransactionMessageFeePayer(payer, createTransactionMessage({ version: 'legacy' })));
  const budget = setTransactionMessageComputeUnitPrice(ctx.computeUnitPriceMicroLamports, setTransactionMessageComputeUnitLimit(limit, message));
  const transaction = compileTransaction(appendTransactionMessageInstructions(instructions, budget));
  return prepareOperation({
    payer: ctx.payer, genesisHash: ctx.chain.genesisHash, reviewFingerprint: ctx.reviewFingerprint, transaction,
    reviewedMessageBytes: transaction.messageBytes, requiredSigners: Object.keys(transaction.signatures),
    programAddress: ctx.chain.programAddress, blockhash: ctx.blockhash, lastValidBlockHeight: ctx.lastValidBlockHeight,
  });
}
