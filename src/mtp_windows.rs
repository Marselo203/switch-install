//! Windows backend: the Windows Portable Devices (WPD) API talks MTP to DBI.
//! The "root" is the PnP id of the device that has DBI's install storages.
use crate::core::Dest;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Devices::PortableDevices::*;
use windows::Win32::System::Com::*;
use windows::core::{GUID, HSTRING, Interface, PWSTR, w};

struct Conn {
    _device: IPortableDevice, // kept open while `content` is used
    content: IPortableDeviceContent,
}

fn init() {
    // Every thread that touches WPD needs COM; a second call on a thread is harmless.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

fn create<T: Interface>(clsid: &GUID) -> windows::core::Result<T> {
    unsafe { CoCreateInstance(clsid, None, CLSCTX_INPROC_SERVER) }
}

/// Copies a COM-allocated string and frees it.
fn take(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as _)) };
    s
}

fn device_ids() -> Vec<String> {
    let Ok(mgr) = create::<IPortableDeviceManager>(&PortableDeviceManager) else { return vec![] };
    unsafe {
        let _ = mgr.RefreshDeviceList();
        let mut n = 0u32;
        if mgr.GetDevices(std::ptr::null_mut(), &mut n).is_err() || n == 0 {
            return vec![];
        }
        let mut ids = vec![PWSTR::null(); n as usize];
        if mgr.GetDevices(ids.as_mut_ptr(), &mut n).is_err() {
            return vec![];
        }
        ids.into_iter().take(n as usize).map(take).collect()
    }
}

fn open(id: &str) -> windows::core::Result<Conn> {
    unsafe {
        let info: IPortableDeviceValues = create(&PortableDeviceValues)?;
        info.SetStringValue(&WPD_CLIENT_NAME, w!("switch-install"))?;
        info.SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 1)?;
        info.SetUnsignedIntegerValue(&WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE, 0x0002_0000)?; // SECURITY_IMPERSONATION
        let device: IPortableDevice = create(&PortableDeviceFTM)?;
        device.Open(&HSTRING::from(id), &info)?;
        let content = device.Content()?;
        Ok(Conn { _device: device, content })
    }
}

/// DBI's storage for `dest`: (object id, free, capacity).
fn storage(conn: &Conn, dest: Dest) -> Option<(String, u64, u64)> {
    // "5: SD Card install" -> "SD Card install", so the number prefix doesn't matter.
    let wanted = dest.folder().split_once(": ").map_or(dest.folder(), |(_, n)| n);
    unsafe {
        let objects = conn.content.EnumObjects(0, WPD_DEVICE_OBJECT_ID, None).ok()?;
        let props = conn.content.Properties().ok()?;
        let keys: IPortableDeviceKeyCollection = create(&PortableDeviceKeyCollection).ok()?;
        for k in [&WPD_OBJECT_NAME, &WPD_STORAGE_DESCRIPTION, &WPD_STORAGE_FREE_SPACE_IN_BYTES, &WPD_STORAGE_CAPACITY] {
            keys.Add(k).ok()?;
        }
        loop {
            let mut ids = [PWSTR::null(); 16];
            let mut got = 0u32;
            let _ = objects.Next(&mut ids, &mut got);
            if got == 0 {
                return None;
            }
            let mut found = None;
            for id in ids.into_iter().take(got as usize) {
                let id = take(id);
                if found.is_some() {
                    continue;
                }
                let Ok(v) = props.GetValues(&HSTRING::from(&id), &keys) else { continue };
                let name = v.GetStringValue(&WPD_OBJECT_NAME).map(take).unwrap_or_default();
                let desc = v.GetStringValue(&WPD_STORAGE_DESCRIPTION).map(take).unwrap_or_default();
                if name.contains(wanted) || desc.contains(wanted) {
                    let free = v.GetUnsignedLargeIntegerValue(&WPD_STORAGE_FREE_SPACE_IN_BYTES).unwrap_or(0);
                    let cap = v.GetUnsignedLargeIntegerValue(&WPD_STORAGE_CAPACITY).unwrap_or(0);
                    found = Some((id, free, cap));
                }
            }
            if found.is_some() {
                return found;
            }
        }
    }
}

/// PnP id of the device running DBI's MTP responder.
pub fn switch_root() -> Option<String> {
    init();
    device_ids().into_iter().find(|id| open(id).ok().is_some_and(|c| storage(&c, Dest::Sd).is_some()))
}

/// (free, total) bytes of a destination.
pub fn space(root: &str, dest: Dest) -> (u64, u64) {
    init();
    open(root).ok().and_then(|c| storage(&c, dest)).map_or((0, 0), |(_, f, t)| (f, t))
}

/// Copies one file into a destination, reporting bytes copied.
/// Stops (and returns Err) when `cancel` is set.
pub fn copy_with_progress(
    file: &Path,
    root: &str,
    dest: Dest,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), String> {
    init();
    let err = |e: windows::core::Error| e.message().to_string();
    let conn = open(root).map_err(err)?;
    let (parent, _, _) = storage(&conn, dest).ok_or("no encuentro el almacenamiento de DBI (¿sigue en modo MTP?)")?;
    let name = HSTRING::from(file.file_name().unwrap_or_default());
    let mut src = File::open(file).map_err(|e| e.to_string())?;
    let size = src.metadata().map_err(|e| e.to_string())?.len();
    unsafe {
        let v: IPortableDeviceValues = create(&PortableDeviceValues).map_err(err)?;
        v.SetStringValue(&WPD_OBJECT_PARENT_ID, &HSTRING::from(&parent)).map_err(err)?;
        v.SetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE, size).map_err(err)?;
        v.SetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME, &name).map_err(err)?;
        v.SetStringValue(&WPD_OBJECT_NAME, &name).map_err(err)?;
        v.SetGuidValue(&WPD_OBJECT_CONTENT_TYPE, &WPD_CONTENT_TYPE_GENERIC_FILE).map_err(err)?;
        v.SetGuidValue(&WPD_OBJECT_FORMAT, &WPD_OBJECT_FORMAT_UNSPECIFIED).map_err(err)?;

        let mut stream: Option<IStream> = None;
        let mut chunk = 0u32;
        conn.content
            .CreateObjectWithPropertiesAndData(&v, &mut stream, &mut chunk, std::ptr::null_mut())
            .map_err(err)?;
        let stream = stream.ok_or("Windows no abrió la copia")?;
        let mut buf = vec![0u8; (chunk as usize).clamp(256 << 10, 4 << 20)];
        let mut done = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = stream.Revert();
                return Err("cancelado".into());
            }
            let n = src.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            let mut off = 0;
            while off < n {
                let mut wrote = 0u32;
                stream
                    .Write(buf[off..n].as_ptr() as _, (n - off) as u32, Some(&mut wrote))
                    .ok()
                    .map_err(|e| format!("la copia se cortó: {}", e.message()))?;
                if wrote == 0 {
                    let _ = stream.Revert();
                    return Err("el Switch dejó de recibir datos (¿DBI sigue en modo MTP?)".into());
                }
                off += wrote as usize;
            }
            done += n as u64;
            progress(done);
        }
        stream.Commit(STGC_DEFAULT).map_err(err)?;
    }
    Ok(())
}
