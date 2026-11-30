//! Keeper RPC consumer of the sole local-harness validator process owner.
use flashpoint_keeper::rpc::{LoopbackRpc, RpcLimits};
use local_harness::localhost::ValidatorProcess;

pub struct Validator {
    process: ValidatorProcess,
    pub rpc: LoopbackRpc,
    pub url: String,
}
impl Validator {
    pub fn start(mint: &str, authority: &str) -> Self {
        let process = ValidatorProcess::start(mint, authority, |url| {
            let rpc = LoopbackRpc::new(url, RpcLimits::default()).unwrap();
            rpc.genesis_hash().is_ok() && rpc.slot(1).is_ok()
        });
        let url = process.url.clone();
        let rpc = LoopbackRpc::new(&url, RpcLimits::default()).unwrap();
        Self { process, rpc, url }
    }
    pub fn socket_census(&mut self) {
        self.process.socket_census();
    }
}
