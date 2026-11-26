//! Windows service integration (install / uninstall / SCM entry point).

use std::ffi::{OsStr, OsString};
use std::time::Duration;

use anyhow::Context;
use tokio::sync::watch;
use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
    ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

use crate::{SERVICE_DISPLAY_NAME, SERVICE_NAME};

define_windows_service!(ffi_service_main, service_main);

pub fn run_dispatcher() -> anyhow::Result<()> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main)
        .context("Can only be started by the Service Control Manager – use `island-core console`")
}

fn service_main(_args: Vec<OsString>) {
    if let Err(e) = run_service() {
        tracing::error!("Service stopped with error: {e:#}");
    }
}

fn run_service() -> anyhow::Result<()> {
    let mock = std::env::args().any(|a| a == "--mock");
    let (tx, rx) = watch::channel(false);
    let handler = move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = tx.send(true);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let status = service_control_handler::register(SERVICE_NAME, handler)?;
    let set = |state, accept| {
        status.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: accept,
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::from_secs(5),
            process_id: None,
        })
    };
    set(
        ServiceState::Running,
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
    )?;
    let result = crate::run(mock, rx, async {});
    set(ServiceState::Stopped, ServiceControlAccept::empty())?;
    result
}

fn manager(access: ServiceManagerAccess) -> anyhow::Result<ServiceManager> {
    ServiceManager::local_computer(None::<&str>, access)
        .context("No access to the Service Control Manager – run as administrator")
}

pub fn install(mock: bool) -> anyhow::Result<()> {
    let mgr = manager(ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE)?;
    let mut args = vec![OsString::from("service")];
    if mock {
        args.push("--mock".into());
    }
    let info = ServiceInfo {
        name: SERVICE_NAME.into(),
        display_name: SERVICE_DISPLAY_NAME.into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: std::env::current_exe()?,
        launch_arguments: args,
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };
    let svc = mgr
        .create_service(
            &info,
            ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::QUERY_STATUS,
        )
        .context("Could not create the service (already installed?)")?;
    svc.set_description(if crate::system_is_german() {
        "Überwacht Hardware, Netzwerk und Systemereignisse für die Island-Leiste."
    } else {
        "Monitors hardware, network and system events for the Island bar."
    })?;
    // Watchdog: restart after crashes (5 s, 3 times per day).
    svc.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86_400)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![
            ServiceAction {
                action_type: ServiceActionType::Restart,
                delay: Duration::from_secs(5),
            };
            3
        ]),
    })?;
    svc.start::<&OsStr>(&[])?;
    println!("Service '{SERVICE_NAME}' installed and started.");
    Ok(())
}

pub fn uninstall() -> anyhow::Result<()> {
    let mgr = manager(ServiceManagerAccess::CONNECT)?;
    let svc = mgr.open_service(
        SERVICE_NAME,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
    )?;
    if svc.query_status()?.current_state != ServiceState::Stopped {
        let _ = svc.stop();
        for _ in 0..50 {
            if svc.query_status()?.current_state == ServiceState::Stopped {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    svc.delete()?;
    println!("Service '{SERVICE_NAME}' removed.");
    Ok(())
}

pub fn start() -> anyhow::Result<()> {
    let mgr = manager(ServiceManagerAccess::CONNECT)?;
    mgr.open_service(SERVICE_NAME, ServiceAccess::START)?
        .start::<&OsStr>(&[])?;
    println!("Service started.");
    Ok(())
}

pub fn stop() -> anyhow::Result<()> {
    let mgr = manager(ServiceManagerAccess::CONNECT)?;
    mgr.open_service(SERVICE_NAME, ServiceAccess::STOP)?
        .stop()?;
    println!("Service stopped.");
    Ok(())
}
