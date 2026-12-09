use std::io;

#[cfg(target_os = "linux")]
mod platform {
    use std::{fs, io::Write, path::PathBuf};

    use super::io;
    use crate::NAME;

    pub struct Startup {
        entry: PathBuf,
        executable: String,
    }

    impl Startup {
        pub fn new() -> io::Result<Self> {
            let config = dirs::config_dir().ok_or_else(|| {
                io::Error::other("Could not locate the user configuration directory")
            })?;
            let executable = std::env::current_exe()?
                .into_os_string()
                .into_string()
                .map_err(|_| io::Error::other("Application path is not UTF-8"))?;
            Ok(Self {
                entry: config.join("autostart").join(format!("{NAME}.desktop")),
                executable,
            })
        }

        pub fn is_enabled(&self) -> io::Result<bool> {
            self.entry.try_exists()
        }

        pub fn enable(&self) -> io::Result<()> {
            let directory = self.entry.parent().expect("autostart directory");
            fs::create_dir_all(directory)?;
            let mut entry = tempfile::NamedTempFile::new_in(directory)?;
            write!(
                entry,
                "[Desktop Entry]\nType=Application\nName={NAME}\nExec={} --background\nStartupNotify=false\nTerminal=false\n",
                quote_exec(&self.executable),
            )?;
            entry.persist(&self.entry).map_err(|error| error.error)?;
            Ok(())
        }

        pub fn disable(&self) -> io::Result<()> {
            match fs::remove_file(&self.entry) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            }
        }
    }

    fn quote_exec(path: &str) -> String {
        let mut quoted = String::from("\"");
        // Desktop Entry string escaping is removed before Exec quoting is parsed.
        for ch in path.chars() {
            match ch {
                '\\' => quoted.push_str(r"\\\\\\\\"),
                '"' | '`' | '$' => {
                    quoted.push_str(r"\\\\");
                    quoted.push(ch);
                }
                '\n' => quoted.push_str(r"\n"),
                '\r' => quoted.push_str(r"\r"),
                '\t' => quoted.push_str(r"\t"),
                '%' => quoted.push_str("%%"),
                _ => quoted.push(ch),
            }
        }
        quoted.push('"');
        quoted
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use auto_launch::{AutoLaunch, AutoLaunchBuilder};

    use super::io;
    use crate::NAME;

    pub struct Startup(AutoLaunch);

    impl Startup {
        pub fn new() -> io::Result<Self> {
            let executable = std::env::current_exe()?;
            let path = executable
                .to_str()
                .ok_or_else(|| io::Error::other("Application path is not UTF-8"))?;
            let mut builder = AutoLaunchBuilder::new();
            builder
                .set_app_name(NAME)
                .set_app_path(path)
                .set_args(&["--background"]);
            #[cfg(target_os = "macos")]
            builder.set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent);
            builder.build().map(Self).map_err(io::Error::other)
        }

        pub fn is_enabled(&self) -> io::Result<bool> {
            self.0.is_enabled().map_err(io::Error::other)
        }

        pub fn enable(&self) -> io::Result<()> {
            self.0.enable().map_err(io::Error::other)
        }

        pub fn disable(&self) -> io::Result<()> {
            self.0.disable().map_err(io::Error::other)
        }
    }
}

pub use platform::Startup;
