//! Pure logic for the read-only `system_get_toggle` tool.

/// Airplane mode on Windows desktops is "all radios off" (see
/// `win::radios::toggle_airplane`): on when a restore file is pending, or when
/// at least one Wi-Fi or Bluetooth radio exists and none is on. None when
/// there is no radio to judge by.
pub fn airplane_from(wifi_bt_on: &[bool], restore_pending: bool) -> Option<bool> {
    if restore_pending {
        return Some(true);
    }
    if wifi_bt_on.is_empty() {
        return None;
    }
    Some(!wifi_bt_on.iter().any(|&on| on))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn airplane_states() {
        assert_eq!(airplane_from(&[false, false], false), Some(true));
        assert_eq!(airplane_from(&[true, false], false), Some(false));
        assert_eq!(airplane_from(&[true], true), Some(true));
        assert_eq!(airplane_from(&[], false), None);
    }
}
