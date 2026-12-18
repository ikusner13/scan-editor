#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Power {
    pub battery: Option<bool>,
    pub saver: Option<bool>,
    pub best_performance: Option<bool>,
}

impl Power {
    pub fn hint(self) -> Option<&'static str> {
        if self.battery == Some(true) {
            Some("Plug in the charger to read faster.")
        } else if self.saver == Some(true) {
            Some("Turn off battery saver to read faster.")
        } else if self.best_performance == Some(false) {
            Some("Choose Best performance in Power mode to read faster.")
        } else {
            None
        }
    }
}

#[cfg(windows)]
pub fn current() -> Power {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return Power::default();
    }
    let battery = match status.ACLineStatus {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    };
    Power {
        battery,
        saver: Some(status.SystemStatusFlag == 1),
        best_performance: battery.and_then(best_performance),
    }
}

#[cfg(windows)]
fn best_performance(battery: bool) -> Option<bool> {
    use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
    use std::sync::LazyLock;
    use uuid::{Uuid, uuid};
    use windows_sys::core::GUID;

    // The Windows 11 power-mode queries may be absent on older installations.
    static DLL: LazyLock<Option<Library>> = LazyLock::new(|| unsafe {
        Library::load_with_flags("powrprof.dll", LOAD_LIBRARY_SEARCH_SYSTEM32).ok()
    });
    let name: &[u8] = if battery {
        b"PowerGetUserConfiguredDCPowerMode"
    } else {
        b"PowerGetUserConfiguredACPowerMode"
    };
    type Query = unsafe extern "system" fn(*mut GUID) -> u32;
    let query = unsafe { DLL.as_ref()?.get::<Query>(name).ok()? };
    let mut id = GUID::default();
    if unsafe { query(&mut id) } != 0 {
        return None;
    }
    // Microsoft powrprof.h power modes: best performance, balanced, best efficiency.
    const BALANCED: Uuid = Uuid::nil();
    const FAST: Uuid = uuid!("ded574b5-45a0-4f42-8737-46345c09c238");
    const EFFICIENT: Uuid = uuid!("961cc777-2547-4f9d-8174-7d86181b8a7a");
    match Uuid::from_fields(id.data1, id.data2, id.data3, &id.data4) {
        FAST => Some(true),
        BALANCED | EFFICIENT => Some(false),
        _ => None,
    }
}

pub fn settings() {
    #[cfg(windows)]
    unsafe {
        use std::ptr::{null, null_mut};
        use windows_sys::{
            Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
            w,
        };
        ShellExecuteW(
            null_mut(),
            null(),
            w!("ms-settings:powersleep"),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
    }
}

#[test]
fn hints_follow_power_changes() {
    let mut power = Power::default();
    assert_eq!(power.hint(), None);
    power.battery = Some(true);
    power.saver = Some(true);
    power.best_performance = Some(false);
    assert!(power.hint().unwrap().contains("charger"));
    power.battery = Some(false);
    assert!(power.hint().unwrap().contains("battery saver"));
    power.saver = Some(false);
    assert!(power.hint().unwrap().contains("Best performance"));
    power.best_performance = Some(true);
    assert_eq!(power.hint(), None);
}
