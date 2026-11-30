//! The existing complete local VOID/refund sequence has one shared SBF owner.
#[path="common/fp005_sbf_void.rs"] mod void_owner;
// inventory: positive
#[test]
fn local_demo_void_refund() { let _=void_owner::execute_void_refund(None); }
