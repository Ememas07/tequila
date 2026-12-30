//! Optional NoExcuse-FG provider for two to five generated pictures per rendered frame.
//! The provider is supplied separately and never installed as the system or upscaler NGX.
use std::ffi::CStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::OnceLock;
use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::core::Interface;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32};
use super::dlss::{Ngx, GetParams, Map, well};

static API: OnceLock<Result<Ngx, String>> = OnceLock::new();
static FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn enabled() -> bool {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    !FAILED.load(std::sync::atomic::Ordering::Relaxed)
        && *INSTALLED.get_or_init(|| {
            std::env::current_exe().is_ok_and(|exe| {
                let dir = exe.with_file_name("mfg3");
                ["nvngx_dlssg.dll", "fsr402_core.dll", "rdna2_int8_static_shaders.bin", "rdna3_mlfg.ini"]
                    .iter().all(|name| dir.join(name).is_file())
            })
        })
}

pub(super) fn failed(reason: &str) {
    FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
    tracing::warn!("FSR MFG: {reason}, reverting to stock FSR 2x");
}

pub(super) fn api(device: &ID3D12Device) -> Result<&'static Ngx, String> {
    API.get_or_init(|| load(device)).as_ref().map_err(Clone::clone)
}

fn load(device: &ID3D12Device) -> Result<Ngx, String> {
    let dir = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("mfg3");
    let file = dir.join("nvngx_dlssg.dll");
    for name in ["fsr402_core.dll", "rdna2_int8_static_shaders.bin", "rdna3_mlfg.ini"] {
        if !dir.join(name).is_file() { return Err(format!("missing {name}")); }
    }
    let path: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: absolute local path. Keep the module alive for the lifetime of the static API.
    let library = unsafe { LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if library.is_null() { return Err(format!("could not load MFG provider nvngx_dlssg.dll: {}", std::io::Error::last_os_error())); }
    let export = |name: &CStr| {
        // SAFETY: named export from the retained provider.
        unsafe { GetProcAddress(library, name.as_ptr().cast()) }.ok_or_else(|| format!("missing {}", name.to_string_lossy()))
    };
    type Init = unsafe extern "C" fn(u64, *const u16, *mut std::ffi::c_void, u32) -> u32;
    // SAFETY: NGX D3D12 entry points, standard C ABI, device valid for initialization.
    unsafe {
        let init: Init = std::mem::transmute(export(c"NVSDK_NGX_D3D12_Init")?);
        let caps: GetParams = std::mem::transmute(export(c"NVSDK_NGX_D3D12_GetCapabilityParameters")?);
        let api = Ngx {
            allocate: std::mem::transmute(export(c"NVSDK_NGX_D3D12_AllocateParameters")?),
            destroy: std::mem::transmute(export(c"NVSDK_NGX_D3D12_DestroyParameters")?),
            create: std::mem::transmute(export(c"NVSDK_NGX_D3D12_CreateFeature")?),
            evaluate: std::mem::transmute(export(c"NVSDK_NGX_D3D12_EvaluateFeature")?),
            release: std::mem::transmute(export(c"NVSDK_NGX_D3D12_ReleaseFeature")?),
        };
        let status = init(0, [0u16].as_ptr(), device.as_raw(), 0x15);
        if !well(status) { return Err(format!("MFG init: {status:#x}")); }
        let mut params = std::ptr::null_mut();
        if !well(caps(&mut params)) || params.is_null() { return Err("MFG capabilities unavailable".into()); }
        let count = super::dlssg::capability(Map(params), super::generate::MFG_MAX);
        (api.destroy)(params);
        if count? < super::generate::MFG_MAX { return Err("Expected the local 6x provider".into()); }
        tracing::info!("FSR MFG: NoExcuse-FG provider ready for 3x-6x");
        Ok(api)
    }
}
