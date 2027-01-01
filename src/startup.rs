use crate::constants;
use crate::logger;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn set_run_on_startup(enable: bool) {
    if enable {
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(err) => {
                logger::error(&format!("Failed to resolve executable path: {err}"));
                return;
            }
        };
        let exe_str = exe.display().to_string();
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Runs {} at logon.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"{}"</Command>
    </Exec>
  </Actions>
</Task>"#,
            constants::APP_TITLE,
            exe_str
        );

        let temp_xml = std::env::temp_dir().join("winmem_rust_startup.xml");
        if fs::write(&temp_xml, xml).is_ok() {
            let out = Command::new("schtasks")
                .args([
                    "/CREATE",
                    "/F",
                    "/TN",
                    constants::APP_TITLE,
                    "/XML",
                    &temp_xml.display().to_string(),
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            let _ = fs::remove_file(&temp_xml);

            if let Ok(o) = out {
                if o.status.success() {
                    return;
                }
            }
        }

        let _ = Command::new("schtasks")
            .args([
                "/CREATE",
                "/F",
                "/SC",
                "ONLOGON",
                "/TN",
                constants::APP_TITLE,
                "/TR",
                &format!("\"{exe_str}\""),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    } else {
        let _ = Command::new("schtasks")
            .args(["/DELETE", "/F", "/TN", constants::APP_TITLE])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}

pub fn set_start_menu_shortcut(enable: bool) {
    let app_data = match std::env::var_os("APPDATA") {
        Some(v) => PathBuf::from(v),
        None => return,
    };
    let shortcut = app_data
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join(format!("{}.lnk", constants::APP_TITLE));

    if !enable {
        let _ = fs::remove_file(&shortcut);
        return;
    }

    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return,
    };

    let ps = format!(
        "$s=(New-Object -COM WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.Save()",
        shortcut.display().to_string().replace('\'', "''"),
        exe.display().to_string().replace('\'', "''")
    );
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}
