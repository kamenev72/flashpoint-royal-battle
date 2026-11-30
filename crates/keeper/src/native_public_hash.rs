//! Streaming public-file SHA256 FFI boundary; it issues no runtime authority.
#[cfg(not(target_os="macos"))]
use sha2::{Digest,Sha256};
fn public_hash_error()->std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData,"owned validator custody refused")
}
// PublicFilePin's streaming SHA256 backend only. ABI: installed macOS SDK
// CommonCrypto/CommonDigest.h; CC_LONG is uint32_t. No cached file results.
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Default)]
struct PublicPinSha256Context {
    count: [u32; 2],
    hash: [u32; 8],
    wbuf: [u32; 16],
}
#[cfg(target_os = "macos")]
#[link(name = "System")]
extern "C" {
    fn CC_SHA256_Init(context: *mut PublicPinSha256Context) -> std::os::raw::c_int;
    fn CC_SHA256_Update(context: *mut PublicPinSha256Context, data: *const std::ffi::c_void, len: u32) -> std::os::raw::c_int;
    fn CC_SHA256_Final(digest: *mut u8, context: *mut PublicPinSha256Context) -> std::os::raw::c_int;
}
#[cfg(target_os = "macos")]
fn checked_cc_result(result: std::os::raw::c_int) -> std::io::Result<()> {
    if result == 1 { Ok(()) } else { Err(public_hash_error()) }
}
#[cfg(target_os = "macos")]
fn checked_cc_len(len: usize) -> std::io::Result<u32> {
    u32::try_from(len).map_err(|_| public_hash_error())
}
#[cfg(target_os = "macos")]
pub(crate) struct PublicPinSha256(PublicPinSha256Context);
#[cfg(target_os = "macos")]
impl PublicPinSha256 {
    pub(crate) fn new() -> std::io::Result<Self> {
        let mut context = PublicPinSha256Context::default();
        // SAFETY: repr(C) matches the public SDK; zeroed integer arrays are
        // valid, initialized, aligned writable storage throughout this call.
        checked_cc_result(unsafe { CC_SHA256_Init(&mut context) })?;
        Ok(Self(context))
    }
    pub(crate) fn update(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let len = checked_cc_len(bytes.len())?;
        if bytes.is_empty() { return Ok(()); }
        // SAFETY: a nonempty Rust slice supplies nonnull readable storage for
        // len bytes; conversion above prevents truncation. C retains no pointer.
        checked_cc_result(unsafe {
            CC_SHA256_Update(&mut self.0, bytes.as_ptr().cast(), len)
        })
    }
    pub(crate) fn finish(mut self) -> std::io::Result<[u8; 32]> {
        let mut digest = [0u8; 32];
        // SAFETY: initialized context and nonnull writable 32-byte output,
        // matching CC_SHA256_DIGEST_LENGTH. Context is consumed exactly once.
        checked_cc_result(unsafe { CC_SHA256_Final(digest.as_mut_ptr(), &mut self.0) })?;
        Ok(digest)
    }
}
#[cfg(not(target_os = "macos"))]
pub(crate) struct PublicPinSha256(Sha256);
#[cfg(not(target_os = "macos"))]
impl PublicPinSha256 {
    pub(crate) fn new() -> std::io::Result<Self> { Ok(Self(Sha256::new())) }
    pub(crate) fn update(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.0.update(bytes);
        Ok(())
    }
    pub(crate) fn finish(self) -> std::io::Result<[u8; 32]> { Ok(self.0.finalize().into()) }
}

#[cfg(all(test,target_os="macos"))]
pub(crate) fn assert_native_abi_and_refusals() {
        assert_eq!(std::mem::size_of::<PublicPinSha256Context>(), 104);
        assert_eq!(std::mem::align_of::<PublicPinSha256Context>(), 4);
        assert!(checked_cc_result(1).is_ok());
        assert!(checked_cc_result(0).is_err());
        assert!(checked_cc_result(-1).is_err());
        assert!(checked_cc_result(2).is_err());
        assert_eq!(checked_cc_len(u32::MAX as usize).unwrap(), u32::MAX);
        assert!(checked_cc_len(u32::MAX as usize + 1).is_err());
}
