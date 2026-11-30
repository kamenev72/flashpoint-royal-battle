//! Allocate a canonical PDA after the instruction has validated that its
//! current account is system-owned and has no data. Shared with later opens.

use anchor_lang::prelude::*;
use anchor_lang::solana_program::{
    program::{invoke, invoke_signed},
    system_instruction,
};

pub fn create_prefunded_pda<'info>(
    payer: &AccountInfo<'info>,
    target: &AccountInfo<'info>,
    system_program: &AccountInfo<'info>,
    space: usize,
    signer_seeds: &[&[u8]],
) -> Result<()> {
    let rent_min = Rent::get()?.minimum_balance(space);
    let top_up = rent_min.saturating_sub(target.lamports());
    if top_up != 0 {
        invoke(
            &system_instruction::transfer(payer.key, target.key, top_up),
            &[payer.clone(), target.clone(), system_program.clone()],
        )?;
    }
    invoke_signed(
        &system_instruction::allocate(
            target.key,
            u64::try_from(space).map_err(|_| ProgramError::InvalidInstructionData)?,
        ),
        &[target.clone(), system_program.clone()],
        &[signer_seeds],
    )?;
    invoke_signed(
        &system_instruction::assign(target.key, &crate::ID),
        &[target.clone(), system_program.clone()],
        &[signer_seeds],
    )?;
    Ok(())
}
