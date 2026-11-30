use std::collections::HashSet;

use serde_json::Value;

fn visit_accounts<'a>(accounts: &'a [Value], names: &mut Vec<&'a str>) {
    for account in accounts {
        let name = account["name"].as_str().expect("IDL account name");
        names.push(name);
        if let Some(address) = account["address"].as_str() {
            assert!(
                !address.starts_with("Sysvar"),
                "IDL account {name} binds a sysvar address"
            );
        }
        if let Some(children) = account["accounts"].as_array() {
            visit_accounts(children, names);
        }
    }
}

// inventory: positive
#[test]
fn idl_declares_no_sysvar_accounts() {
    let idl: Value = serde_json::from_str(include_str!("../../../idl/market.json"))
        .expect("generated Anchor IDL is valid JSON");
    assert_eq!(idl["address"], flashpoint_market::ID.to_string());

    let instructions = idl["instructions"].as_array().expect("IDL instructions");
    let names: HashSet<&str> = instructions
        .iter()
        .map(|ix| ix["name"].as_str().expect("instruction name"))
        .collect();
    for required in [
        "init_config",
        "set_authorities",
        "create_market",
        "open_position",
        "open_referral_accrual",
        "open_referrer_ledger",
        "buy",
        "sweep_referral",
        "claim_referral",
        "pause",
        "resume",
        "extend_admission",
        "void",
        "settle_position",
    ] {
        assert!(names.contains(required), "IDL missing {required}");
    }

    let forbidden = [
        "clock",
        "rent",
        "instructions",
        "slot_hashes",
        "epoch_schedule",
        "recent_blockhashes",
    ];
    for ix in instructions {
        let mut account_names = Vec::new();
        visit_accounts(
            ix["accounts"].as_array().expect("IDL instruction accounts"),
            &mut account_names,
        );
        for name in account_names {
            assert!(
                !name.to_ascii_lowercase().contains("sysvar") && !forbidden.contains(&name),
                "IDL instruction {} declares sysvar account {name}",
                ix["name"]
            );
        }
    }

    let create = instructions
        .iter()
        .find(|ix| ix["name"] == "create_market")
        .expect("create_market IDL");
    assert_eq!(create["args"][0]["name"], "args");
    assert_eq!(
        create["args"][0]["type"]["defined"]["name"],
        "CreateMarketArgs"
    );

    let open_ledger = instructions
        .iter()
        .find(|ix| ix["name"] == "open_referrer_ledger")
        .expect("open_referrer_ledger IDL");
    assert!(open_ledger["args"].as_array().unwrap().is_empty());
    let sweep = instructions
        .iter()
        .find(|ix| ix["name"] == "sweep_referral")
        .expect("sweep_referral IDL");
    assert!(sweep["args"].as_array().unwrap().is_empty());
    let sweep_accounts = sweep["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|account| account["name"].as_str().unwrap())
        .collect::<HashSet<_>>();
    for name in [
        "market",
        "referrer",
        "referral_accrual",
        "referrer_ledger",
        "vault",
        "referral_vault",
    ] {
        assert!(sweep_accounts.contains(name), "sweep IDL missing {name}");
    }
    let claim = instructions
        .iter()
        .find(|ix| ix["name"] == "claim_referral")
        .expect("claim_referral IDL");
    assert_eq!(claim["args"].as_array().unwrap().len(), 1);
    assert_eq!(claim["args"][0]["name"], "amount");
    assert_eq!(claim["args"][0]["type"], "u64");
    let referrer = claim["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|account| account["name"] == "referrer")
        .expect("claim requires referrer account");
    assert_eq!(referrer["signer"], true);
}
