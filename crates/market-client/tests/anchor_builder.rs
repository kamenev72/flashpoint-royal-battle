use anchor_lang::solana_program::{instruction::Instruction, pubkey::Pubkey};
use anchor_lang::{InstructionData, ToAccountMetas};
use market_client::{accounts, instruction, InitAuthorities, ID};

#[test]
fn anchor_reexport_builds_program_instruction_without_compute_budget() {
    let key = |n| Pubkey::new_from_array([n; 32]);
    let accounts = accounts::InitConfig {
        config: key(1),
        referral_vault: key(2),
        payer: key(3),
        upgrade_authority: key(4),
        program_data: key(5),
        usdc_mint: key(6),
        treasury_destination: key(7),
        token_program: key(8),
        system_program: key(9),
        event_authority: key(10),
        program: ID,
    };
    let args = instruction::InitConfig {
        authorities: InitAuthorities {
            admin: key(11),
            creator_authority: key(12),
            resolver_authority: key(13),
            pauser_authority: key(14),
        },
    };
    let ix = Instruction {
        program_id: ID,
        accounts: accounts.to_account_metas(None),
        data: args.data(),
    };

    assert_eq!(ix.program_id, ID);
    assert_eq!(ix.accounts[2].pubkey, key(3));
    assert!(ix.accounts[2].is_signer);
    assert_eq!(ix.accounts[3].pubkey, key(4));
    assert!(ix.accounts[3].is_signer);
    // sha256("global:init_config")[..8], independent of the generated builder.
    assert_eq!(
        &ix.data[..8],
        &[0x17, 0xeb, 0x73, 0xe8, 0xa8, 0x60, 0x01, 0xe7]
    );
    let built_instructions = [ix];
    assert_eq!(built_instructions.len(), 1);
    assert!(built_instructions.iter().all(|instruction| {
        instruction.program_id.to_string() != "ComputeBudget111111111111111111111111111111"
    }));
}
