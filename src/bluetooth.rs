use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct BluetoothDeviceInfo {
    /// Canonical uppercase MAC address, e.g. "A4:08:09:C9:F4:81" (unique key).
    pub mac: String,
    pub name: String,
    pub manufacturer_id: Option<u16>,
    pub manufacturer_name: String,
    pub bt_version: Option<String>,
    pub is_boat: bool,
    pub is_jieli: bool,
    pub is_audio: bool,
}

/// Scans Windows paired Bluetooth devices from the registry, deduplicated uniquely by MAC address.
#[cfg(target_os = "windows")]
pub fn scan_paired_bluetooth_devices() -> Vec<BluetoothDeviceInfo> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_BINARY, REG_DWORD, REG_VALUE_TYPE, RegCloseKey,
        RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    let mut by_mac: BTreeMap<String, BluetoothDeviceInfo> = BTreeMap::new();
    let root_path: Vec<u16> =
        "SYSTEM\\CurrentControlSet\\Services\\BTHPORT\\Parameters\\Devices\0"
            .encode_utf16()
            .collect();

    unsafe {
        let mut root_key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(root_path.as_ptr()),
            Some(0),
            KEY_READ,
            &mut root_key,
        ) != ERROR_SUCCESS
        {
            return Vec::new();
        }

        let mut index: u32 = 0;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let err = RegEnumKeyExW(
                root_key,
                index,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                None,
                None,
            );
            if err != ERROR_SUCCESS {
                break;
            }
            index += 1;

            let raw_subkey = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let Some(mac) = format_mac(&raw_subkey) else {
                continue;
            };

            let sub_wide: Vec<u16> = raw_subkey.encode_utf16().chain(Some(0)).collect();
            let mut dev_key = HKEY::default();
            if RegOpenKeyExW(
                root_key,
                PCWSTR(sub_wide.as_ptr()),
                Some(0),
                KEY_READ,
                &mut dev_key,
            ) != ERROR_SUCCESS
            {
                continue;
            }

            let name = read_reg_bt_name(dev_key).unwrap_or_else(|| format!("Bluetooth {mac}"));
            let manufacturer_id = read_reg_dword(dev_key, "ManufacturerId").map(|v| v as u16);
            let lmp_version = read_reg_dword(dev_key, "LmpVersion");
            let cod = read_reg_dword(dev_key, "COD").unwrap_or(0);

            let _ = RegCloseKey(dev_key);

            let is_jieli = manufacturer_id == Some(0x05D6);
            let is_boat_name = looks_like_boat_name(&name);
            let is_boat = is_boat_name || (is_jieli && is_audio_cod(cod));
            let is_audio = is_audio_cod(cod) || is_boat_name;

            let manufacturer_name = manufacturer_id
                .map(lookup_bt_manufacturer)
                .unwrap_or_else(|| "Unknown".to_string());

            let bt_version = lmp_version.and_then(lmp_version_label);

            by_mac.entry(mac.clone()).or_insert(BluetoothDeviceInfo {
                mac,
                name,
                manufacturer_id,
                manufacturer_name,
                bt_version,
                is_boat,
                is_jieli,
                is_audio,
            });
        }

        let _ = RegCloseKey(root_key);
    }

    let mut list: Vec<BluetoothDeviceInfo> = by_mac.into_values().collect();
    list.sort_by(|a, b| {
        b.is_boat
            .cmp(&a.is_boat)
            .then_with(|| b.is_audio.cmp(&a.is_audio))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.mac.cmp(&b.mac))
    });
    return list;

    unsafe fn read_reg_dword(hkey: HKEY, value: &str) -> Option<u32> {
        let wide: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        let mut val_type = REG_VALUE_TYPE::default();
        let mut data: u32 = 0;
        let mut len: u32 = std::mem::size_of::<u32>() as u32;
        let res = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(wide.as_ptr()),
                None,
                Some(&mut val_type),
                Some(&mut data as *mut u32 as *mut u8),
                Some(&mut len),
            )
        };
        if res == ERROR_SUCCESS && val_type == REG_DWORD {
            Some(data)
        } else {
            None
        }
    }

    unsafe fn read_reg_bt_name(hkey: HKEY) -> Option<String> {
        let wide: Vec<u16> = "Name\0".encode_utf16().collect();
        let mut val_type = REG_VALUE_TYPE::default();
        let mut buf = [0u8; 256];
        let mut len = buf.len() as u32;
        let res = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(wide.as_ptr()),
                None,
                Some(&mut val_type),
                Some(buf.as_mut_ptr()),
                Some(&mut len),
            )
        };
        if res == ERROR_SUCCESS && val_type == REG_BINARY && len > 0 {
            let slice = &buf[..len as usize];
            let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            let s = String::from_utf8_lossy(&slice[..end]).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
        None
    }
}

#[cfg(not(target_os = "windows"))]
pub fn scan_paired_bluetooth_devices() -> Vec<BluetoothDeviceInfo> {
    Vec::new()
}

fn format_mac(raw: &str) -> Option<String> {
    let hex: String = raw.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 12 {
        return None;
    }
    let up = hex.to_ascii_uppercase();
    Some(format!(
        "{}:{}:{}:{}:{}:{}",
        &up[0..2],
        &up[2..4],
        &up[4..6],
        &up[6..8],
        &up[8..10],
        &up[10..12]
    ))
}

fn is_audio_cod(cod: u32) -> bool {
    let major_class = (cod >> 8) & 0x1F;
    let has_audio_service = (cod & 0x20_0000) != 0;
    let has_rendering_service = (cod & 0x04_0000) != 0;
    major_class == 4 || has_audio_service || has_rendering_service
}

pub fn looks_like_boat_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("aavante")
        || lower.contains("boat")
        || lower.contains("airdopes")
        || lower.contains("rockerz")
        || lower.contains("stone ")
        || lower.starts_with("stone")
        || lower.contains("nirvana")
        || lower.contains("partypal")
        || lower.contains("immortal")
        || lower.contains("bassheads")
        || lower.contains("blitz")
}

fn lmp_version_label(lmp: u32) -> Option<String> {
    let v = match lmp {
        6 => "BT 4.0",
        7 => "BT 4.1",
        8 => "BT 4.2",
        9 => "BT 5.0",
        10 => "BT 5.1",
        11 => "BT 5.2",
        12 => "BT 5.3",
        13 => "BT 5.4",
        14 => "BT 6.0",
        _ => return None,
    };
    Some(v.to_string())
}

fn lookup_bt_manufacturer(id: u16) -> String {
    match id {
        0x05D6 => "JieLi (0x05D6)".into(),
        0x03E0 => "Actions (0x03E0)".into(),
        0x0642 => "Bluetrum (0x0642)".into(),
        0x054C => "Sony (0x054C)".into(),
        0x046D => "Logitech (0x046D)".into(),
        0x000A => "Qualcomm/CSR (0x000A)".into(),
        0x001D => "Qualcomm (0x001D)".into(),
        0x000F => "Broadcom (0x000F)".into(),
        0x0046 => "MediaTek (0x0046)".into(),
        0x004C => "Apple (0x004C)".into(),
        0x0075 => "Samsung (0x0075)".into(),
        0x00E0 => "Google (0x00E0)".into(),
        0x0171 => "Amazon (0x0171)".into(),
        0x005D => "Realtek (0x005D)".into(),
        0x0002 => "Intel (0x0002)".into(),
        other => format!("0x{other:04X}"),
    }
}
