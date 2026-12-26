//! Identity of the peer of a Unix socket: `LOCAL_PEERTOKEN`, then `SecCodeCopyGuestWithAttributes` against a requirement.
//! This file is also used by the engine (`#[path]`): a single source for both checks.
//! A single check is not enough: the caller rereads the token after each
//! read and requires the same pid and the same `pidversion`.
#![allow(dead_code, non_upper_case_globals)]
use std::os::raw::{c_char, c_int, c_void};

type CFTypeRef = *const c_void;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDataCreate(alloc: CFTypeRef, bytes: *const u8, len: isize) -> CFTypeRef;
    fn CFStringCreateWithCString(alloc: CFTypeRef, s: *const c_char, enc: u32) -> CFTypeRef;
    fn CFNumberCreate(alloc: CFTypeRef, kind: isize, value: *const c_void) -> CFTypeRef;
    fn CFDictionaryCreate(
        alloc: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        n: isize,
        kcb: *const c_void,
        vcb: *const c_void,
    ) -> CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
}

#[link(name = "Security", kind = "framework")]
extern "C" {
    fn SecCodeCopyGuestWithAttributes(
        host: CFTypeRef,
        attrs: CFTypeRef,
        flags: u32,
        guest: *mut CFTypeRef,
    ) -> i32;
    fn SecRequirementCreateWithString(text: CFTypeRef, flags: u32, req: *mut CFTypeRef) -> i32;
    fn SecCodeCheckValidity(code: CFTypeRef, flags: u32, req: CFTypeRef) -> i32;
    static kSecGuestAttributeAudit: CFTypeRef;
    static kSecGuestAttributePid: CFTypeRef;
}

const SOL_LOCAL: c_int = 0;
const LOCAL_PEERTOKEN: c_int = 0x006;
const UTF8: u32 = 0x0800_0100;

/// `audit_token_t`: auid, euid, egid, ruid, rgid, pid, asid, pidversion.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Token(pub [u32; 8]);

impl Token {
    pub fn euid(&self) -> u32 {
        self.0[1]
    }
    pub fn pid(&self) -> i32 {
        self.0[5] as i32
    }
    pub fn pid_version(&self) -> u32 {
        self.0[7]
    }
}

/// Token of the last process that touched the socket (not necessarily the one that connected).
pub fn peer_token(fd: c_int) -> Option<Token> {
    let mut raw = [0u32; 8];
    let mut len = std::mem::size_of_val(&raw) as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            fd,
            SOL_LOCAL,
            LOCAL_PEERTOKEN,
            raw.as_mut_ptr().cast(),
            &mut len,
        )
    };
    (rc == 0 && len as usize == std::mem::size_of_val(&raw)).then_some(Token(raw))
}

struct Owned(CFTypeRef);
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

fn requirement(text: &str) -> Option<Owned> {
    let c = std::ffi::CString::new(text).ok()?;
    let s = Owned(unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) });
    if s.0.is_null() {
        return None;
    }
    let mut req: CFTypeRef = std::ptr::null();
    let st = unsafe { SecRequirementCreateWithString(s.0, 0, &mut req) };
    (st == 0 && !req.is_null()).then_some(Owned(req))
}

fn guest(key: CFTypeRef, value: Owned) -> Option<Owned> {
    if value.0.is_null() {
        return None;
    }
    let keys = [key];
    let values = [value.0];
    let attrs = Owned(unsafe {
        CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        )
    });
    if attrs.0.is_null() {
        return None;
    }
    let mut code: CFTypeRef = std::ptr::null();
    let st = unsafe { SecCodeCopyGuestWithAttributes(std::ptr::null(), attrs.0, 0, &mut code) };
    (st == 0 && !code.is_null()).then_some(Owned(code))
}

/// Does the process designated by this token satisfy the requirement? False on any error.
pub fn token_satisfies(token: &Token, req_text: &str) -> bool {
    let Some(req) = requirement(req_text) else {
        return false;
    };
    let data = Owned(unsafe { CFDataCreate(std::ptr::null(), token.0.as_ptr().cast(), 32) });
    let Some(code) = guest(unsafe { kSecGuestAttributeAudit }, data) else {
        return false;
    };
    unsafe { SecCodeCheckValidity(code.0, 0, req.0) == 0 }
}

/// Same check for a pid (the hook's parent). Weaker than a token: a pid gets reused.
pub fn pid_satisfies(pid: i32, req_text: &str) -> bool {
    let Some(req) = requirement(req_text) else {
        return false;
    };
    let n = Owned(unsafe { CFNumberCreate(std::ptr::null(), 3, (&pid as *const i32).cast()) });
    let Some(code) = guest(unsafe { kSecGuestAttributePid }, n) else {
        return false;
    };
    unsafe { SecCodeCheckValidity(code.0, 0, req.0) == 0 }
}

/// Complete check of a peer: same user, conforming signature. Returns the token to compare against the following reads.
pub fn check_peer(fd: c_int, req_text: &str) -> Option<Token> {
    let token = peer_token(fd)?;
    if token.euid() != unsafe { libc::geteuid() } {
        return None;
    }
    token_satisfies(&token, req_text).then_some(token)
}

/// Recheck after a read: same pid, same `pidversion`, requirement still satisfied.
pub fn still_same(fd: c_int, first: &Token, req_text: &str) -> bool {
    match peer_token(fd) {
        Some(now) => {
            now.pid() == first.pid()
                && now.pid_version() == first.pid_version()
                && token_satisfies(&now, req_text)
        }
        None => false,
    }
}
