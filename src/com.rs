//! DLL entry points: class factory and registration.
use crate::driver::{Driver, CLSID, NAME, OBJECTS};
use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering::*};
use windows::core::{GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::*;

static MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static LOCKS: AtomicU32 = AtomicU32::new(0);
const IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
const ICLASSFACTORY: GUID = GUID::from_u128(0x00000001_0000_0000_C000_000000000046);

#[repr(C)]
struct FactoryVt {
    qi: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    create: unsafe extern "system" fn(*mut c_void, *mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    lock: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
}
#[repr(C)]
struct Factory(&'static FactoryVt);
static FVT: FactoryVt = FactoryVt { qi, add_ref, release, create, lock };
static FACTORY: Factory = Factory(&FVT);

unsafe extern "system" fn qi(t: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if *iid == IUNKNOWN || *iid == ICLASSFACTORY { *out = t; S_OK } else { *out = std::ptr::null_mut(); E_NOINTERFACE }
}
unsafe extern "system" fn add_ref(_: *mut c_void) -> u32 { 2 }
unsafe extern "system" fn release(_: *mut c_void) -> u32 { 1 }
unsafe extern "system" fn create(_: *mut c_void, outer: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    *out = std::ptr::null_mut();
    if !outer.is_null() { return CLASS_E_NOAGGREGATION }
    let d = Driver::create();
    let vt = &**(d as *const *const crate::abi::VTable);
    let hr = (vt.qi)(d, iid, out);
    (vt.release)(d);
    hr
}
unsafe extern "system" fn lock(_: *mut c_void, on: i32) -> HRESULT { if on != 0 { LOCKS.fetch_add(1, AcqRel); } else { LOCKS.fetch_sub(1, AcqRel); } S_OK }

#[no_mangle]
unsafe extern "system" fn DllMain(h: *mut c_void, reason: u32, _: *mut c_void) -> i32 { if reason == 1 { MODULE.store(h, Release); } 1 }
#[no_mangle]
unsafe extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if *clsid != CLSID { *out = std::ptr::null_mut(); return CLASS_E_CLASSNOTAVAILABLE }
    qi(&FACTORY as *const _ as _, iid, out)
}
#[no_mangle]
extern "system" fn DllCanUnloadNow() -> HRESULT { if OBJECTS.load(Acquire) == 0 && LOCKS.load(Acquire) == 0 { S_OK } else { S_FALSE } }

fn set(key: &str, name: Option<&str>, val: &str) -> WIN32_ERROR {
    let v: Vec<u16> = val.encode_utf16().chain([0]).collect();
    let n = name.map(HSTRING::from);
    unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), n.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr())), REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2) }
}
fn clsid_key() -> String { format!("SOFTWARE\\Classes\\CLSID\\{{{CLSID:?}}}") }
#[no_mangle]
extern "system" fn DllRegisterServer() -> HRESULT {
    let mut p = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(Some(HMODULE(MODULE.load(Acquire))), &mut p) } as usize;
    if n == 0 || n >= p.len() { return E_FAIL }
    let (k, a, id) = (clsid_key(), format!("SOFTWARE\\ASIO\\{NAME}"), format!("{{{CLSID:?}}}"));
    let inproc = format!("{k}\\InprocServer32");
    for (key, name, val) in [(&k, None, NAME), (&inproc, None, &String::from_utf16_lossy(&p[..n])), (&inproc, Some("ThreadingModel"), "Both"), (&a, Some("CLSID"), &id), (&a, Some("Description"), NAME)] {
        let e = set(key, name, val);
        if e != ERROR_SUCCESS { return e.to_hresult() }
    }
    S_OK
}
#[no_mangle]
extern "system" fn DllUnregisterServer() -> HRESULT {
    for k in [clsid_key(), format!("SOFTWARE\\ASIO\\{NAME}")] {
        let e = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(k)) };
        if e != ERROR_SUCCESS && e != ERROR_FILE_NOT_FOUND { return e.to_hresult() }
    }
    S_OK
}
