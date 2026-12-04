// Not for tests, which would have no console to print their results to.
#![cfg_attr(not(test), windows_subsystem = "windows")]

#[cfg(all(not(feature = "pcap"), feature = "pktmon"))]
use std::env;
mod app;
mod games;
mod pcapng;
mod themes;
mod ui;

const APP_ID: &str = "Stardb Exporter";

// Since Rust 1.100, std imports WaitOnAddress/WakeByAddress* through an import
// library instead of raw-dylib, so link.exe binds each one to the first library
// after the object that references it. pcap depends on windows-sys 0.36, whose
// windows.lib maps these functions to vertdll.dll (the VBS enclave runtime), and
// it comes before std's synchronization.lib on the link line: the exe then dies
// with 0xC0000005 the first time a thread parks, before anything is logged
// (https://github.com/rust-lang/rust/issues/165915). Referencing them from this crate's
// own object binds them to synchronization.lib before any dependency is linked.
#[cfg(all(windows, feature = "pcap"))]
mod synch_imports {
    use std::ffi::c_void;

    #[link(name = "synchronization")]
    unsafe extern "system" {
        fn WaitOnAddress(address: *const c_void, compare: *const c_void, size: usize, ms: u32)
        -> i32;
        fn WakeByAddressSingle(address: *const c_void);
        fn WakeByAddressAll(address: *const c_void);
    }

    #[used]
    static WAIT: unsafe extern "system" fn(*const c_void, *const c_void, usize, u32) -> i32 =
        WaitOnAddress;
    #[used]
    static WAKE: [unsafe extern "system" fn(*const c_void); 2] =
        [WakeByAddressSingle, WakeByAddressAll];
}

fn main() -> anyhow::Result<()> {
    let _guard = tracing_init()?;

    #[cfg(all(not(feature = "pcap"), feature = "pktmon"))]
    if !unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().into() } {
        tracing::info!("Asking for admin permissions...");
        escalate_to_admin().expect("Error: failed to escalate privileges for pktmon version");
    }

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_min_inner_size([400.0, 300.0])
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!(
                "../icons/icon.png"
            ))?),
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        APP_ID,
        native_options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;

    Ok(())
}

fn tracing_init() -> anyhow::Result<tracing_appender::non_blocking::WorkerGuard> {
    let mut storage_dir =
        anyhow::Context::context(eframe::storage_dir(APP_ID), "Storage dir not found")?;
    storage_dir.push("log");

    let appender = tracing_appender::rolling::daily(storage_dir, "log");
    let (non_blocking_appender, guard) = tracing_appender::non_blocking(appender);

    tracing_subscriber::fmt()
        .with_writer(non_blocking_appender)
        .with_ansi(false)
        .init();
    tracing::info!("Tracing initialized and logging to file.");

    // There's no console to print them to, and they are what a ticket needs most.
    std::panic::set_hook(Box::new(|info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!("{info}\n{backtrace}");
    }));

    Ok(guard)
}

#[cfg(all(not(feature = "pcap"), feature = "pktmon"))]
fn escalate_to_admin() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Console::GetConsoleWindow;
    use windows::Win32::UI::Shell::{
        SEE_MASK_NO_CONSOLE, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GW_OWNER, GetWindow, SW_SHOWNORMAL};
    use windows::core::PCWSTR;
    use windows::core::w;

    let args_str = env::args().skip(1).collect::<Vec<_>>().join(" ");

    let exe_path = env::current_exe()
        .expect("Failed to get current exe")
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let args = args_str.encode_utf16().chain(Some(0)).collect::<Vec<_>>();

    unsafe {
        let mut options = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NO_CONSOLE,
            hwnd: GetWindow(GetConsoleWindow(), GW_OWNER).unwrap_or(GetConsoleWindow()),
            lpVerb: w!("runas"),
            lpFile: PCWSTR(exe_path.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            lpDirectory: PCWSTR::null(),
            nShow: SW_SHOWNORMAL.0,
            lpIDList: std::ptr::null_mut(),
            lpClass: PCWSTR::null(),
            dwHotKey: 0,
            ..Default::default()
        };

        ShellExecuteExW(&mut options)?;
    };

    // Exit the current process since we launched a new elevated one
    std::process::exit(0);
}
