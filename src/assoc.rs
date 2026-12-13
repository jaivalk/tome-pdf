use std::env;
use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

const PROG_ID: &str = "TomePDF.Document";

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn set_reg_sz(hkey: HKEY, name: Option<&str>, value: &str) -> Result<(), String> {
    let wide_val = to_wide(value);
    let bytes = unsafe {
        std::slice::from_raw_parts(wide_val.as_ptr() as *const u8, wide_val.len() * 2)
    };
    let name_wide = name.map(to_wide);
    let name_pcw = name_wide
        .as_ref()
        .map(|w| PCWSTR(w.as_ptr()))
        .unwrap_or(PCWSTR::null());

    unsafe {
        RegSetValueExW(hkey, name_pcw, 0, REG_SZ, Some(bytes))
            .ok()
            .map_err(|e| format!("RegSetValueExW failed: {e}"))
    }
}

fn create_key(subkey: &str) -> Result<HKEY, String> {
    let wide = to_wide(subkey);
    let mut hkey = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(|e| format!("RegCreateKeyExW({subkey}) failed: {e}"))?;
    }
    Ok(hkey)
}

/// Checks if TomePDF is registered under HKCU\Software\Classes\.pdf.
pub fn is_pdf_associated() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Classes\.pdf"),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut buf = [0u16; 128];
        let mut size = (buf.len() * 2) as u32;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR::null(),
            None,
            None,
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok {
            return false;
        }
        let len = (size as usize / 2).saturating_sub(1);
        String::from_utf16_lossy(&buf[..len]) == PROG_ID
    }
}

/// Registers TomePDF as a portable per-user PDF handler (no admin rights or installer needed).
pub fn register_pdf_association() -> Result<(), String> {
    let exe = env::current_exe().map_err(|e| format!("Cannot locate exe: {e}"))?;
    let exe_str = exe.to_string_lossy();

    let hk_prog = create_key(&format!(r"Software\Classes\{PROG_ID}"))?;
    let r1 = set_reg_sz(hk_prog, None, "TomePDF Document");
    unsafe { let _ = RegCloseKey(hk_prog); }
    r1?;

    let hk_icon = create_key(&format!(r"Software\Classes\{PROG_ID}\DefaultIcon"))?;
    let r2 = set_reg_sz(hk_icon, None, &format!("\"{exe_str}\",0"));
    unsafe { let _ = RegCloseKey(hk_icon); }
    r2?;

    let hk_cmd = create_key(&format!(r"Software\Classes\{PROG_ID}\shell\open\command"))?;
    let r3 = set_reg_sz(hk_cmd, None, &format!("\"{exe_str}\" \"%1\""));
    unsafe { let _ = RegCloseKey(hk_cmd); }
    r3?;

    let hk_prev = create_key(&format!(r"Software\Classes\{PROG_ID}\shell\preview"))?;
    let _ = set_reg_sz(hk_prev, None, "Quick Preview with TomePDF");
    let _ = set_reg_sz(hk_prev, Some("Icon"), &format!("\"{exe_str}\",0"));
    unsafe { let _ = RegCloseKey(hk_prev); }

    let hk_prev_cmd = create_key(&format!(r"Software\Classes\{PROG_ID}\shell\preview\command"))?;
    let r3b = set_reg_sz(hk_prev_cmd, None, &format!("\"{exe_str}\" --preview \"%1\""));
    unsafe { let _ = RegCloseKey(hk_prev_cmd); }
    r3b?;

    let hk_sys_prev = create_key(r"Software\Classes\SystemFileAssociations\.pdf\shell\TomePDF.Preview")?;
    let _ = set_reg_sz(hk_sys_prev, None, "Quick Preview with TomePDF");
    let _ = set_reg_sz(hk_sys_prev, Some("Icon"), &format!("\"{exe_str}\",0"));
    unsafe { let _ = RegCloseKey(hk_sys_prev); }

    let hk_sys_prev_cmd = create_key(r"Software\Classes\SystemFileAssociations\.pdf\shell\TomePDF.Preview\command")?;
    let r3c = set_reg_sz(hk_sys_prev_cmd, None, &format!("\"{exe_str}\" --preview \"%1\""));
    unsafe { let _ = RegCloseKey(hk_sys_prev_cmd); }
    r3c?;

    let hk_ext = create_key(r"Software\Classes\.pdf")?;
    let r4 = set_reg_sz(hk_ext, None, PROG_ID);
    unsafe { let _ = RegCloseKey(hk_ext); }
    r4?;

    let hk_ow = create_key(r"Software\Classes\.pdf\OpenWithProgids")?;
    let r5 = set_reg_sz(hk_ow, Some(PROG_ID), "");
    unsafe { let _ = RegCloseKey(hk_ow); }
    r5?;

    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(())
}

/// Cleanly removes TomePDF's per-user HKCU file association.
pub fn unregister_pdf_association() -> Result<(), String> {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Classes\.pdf"),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .is_ok()
        {
            let _ = RegDeleteValueW(hkey, PCWSTR::null());
            let _ = RegCloseKey(hkey);
        }
        let mut hk_ow = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Classes\.pdf\OpenWithProgids"),
            0,
            KEY_WRITE,
            &mut hk_ow,
        )
        .is_ok()
        {
            let _ = RegDeleteValueW(hk_ow, w!("TomePDF.Document"));
            let _ = RegCloseKey(hk_ow);
        }
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, w!(r"Software\Classes\TomePDF.Document"));
        let _ = RegDeleteTreeW(
            HKEY_CURRENT_USER,
            w!(r"Software\Classes\SystemFileAssociations\.pdf\shell\TomePDF.Preview"),
        );
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(())
}
