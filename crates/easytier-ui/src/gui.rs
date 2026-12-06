#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, target_os = "macos"))]
mod desktop {
    use easytier_ui::connection::{Connection, Status, create_profile};
    use eframe::egui;
    use std::{env, fs, io, path::PathBuf, time::Duration};

    struct App {
        connection: Connection,
        profile: Option<PathBuf>,
        name: String,
        password: String,
        peer: String,
        error: Option<String>,
    }

    impl App {
        fn connect(&mut self, path: PathBuf) {
            self.error = self.connection.connect(&path).err().map(|e| e.to_string());
            self.profile = Some(path);
        }

        fn save_and_connect(&mut self) {
            let Some(path) = profile_dialog().set_file_name("network.toml").save_file() else {
                return;
            };
            match create_profile(&path, &self.name, &self.password, &self.peer) {
                Ok(()) => {
                    self.password.clear();
                    self.connect(path);
                }
                Err(error) => self.error = Some(error.to_string()),
            }
        }

        fn profile_controls(&mut self, ui: &mut egui::Ui) {
            ui.horizontal(|ui| {
                if ui.button("导入 TOML…").clicked()
                    && let Some(path) = profile_dialog().pick_file()
                {
                    self.profile = Some(path);
                    self.error = None;
                }
                if ui.button("新建").clicked() {
                    self.profile = None;
                    self.error = None;
                }
            });
            if let Some(path) = &self.profile {
                ui.label(path.display().to_string());
                if ui.button("连接").clicked() {
                    self.connect(path.clone());
                }
                return;
            }
            ui.label("网络名称");
            ui.text_edit_singleline(&mut self.name);
            ui.label("网络密码");
            ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
            ui.label("连接节点");
            ui.add(egui::TextEdit::singleline(&mut self.peer).hint_text("tcp://host:11010"));
            ui.small("密码将写入 TOML，请勿共享该文件。高级设置请直接编辑 TOML。");
            let complete = !self.name.trim().is_empty()
                && !self.password.is_empty()
                && !self.peer.trim().is_empty();
            if ui
                .add_enabled(complete, egui::Button::new("保存并连接…"))
                .clicked()
            {
                self.save_and_connect();
            }
        }
    }

    impl eframe::App for App {
        fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
            if let Err(error) = self.connection.poll() {
                self.error = Some(error.to_string());
            }
            let status = self.connection.status();
            if status != Status::Stopped {
                context.request_repaint_after(Duration::from_millis(150));
            }
            egui::CentralPanel::default().show(context, |ui| {
                ui.heading("EasyTier");
                ui.label(match status {
                    Status::Stopped => "未连接",
                    Status::Checking => "正在检查配置…",
                    Status::Running => "核心运行中 · 未核实网络连通性",
                });
                ui.separator();
                if status == Status::Stopped {
                    self.profile_controls(ui);
                } else if ui.button("断开").clicked() {
                    self.connection.disconnect();
                }
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            });
        }
    }

    fn profile_dialog() -> rfd::FileDialog {
        rfd::FileDialog::new().add_filter("EasyTier TOML", &["toml"])
    }

    fn load_font(context: &egui::Context) {
        #[cfg(target_os = "macos")]
        let paths = [
            PathBuf::from("/System/Library/Fonts/STHeiti Medium.ttc"),
            PathBuf::from("/System/Library/Fonts/Hiragino Sans GB.ttc"),
        ];
        #[cfg(windows)]
        let paths = {
            let fonts =
                PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
                    .join("Fonts");
            [fonts.join("msyh.ttc"), fonts.join("simsun.ttc")]
        };
        if let Some(data) = paths.iter().find_map(|path| fs::read(path).ok()) {
            let mut fonts = egui::FontDefinitions::default();
            let name = "system-cjk".to_owned();
            fonts
                .font_data
                .insert(name.clone(), egui::FontData::from_owned(data).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push(name);
            context.set_fonts(fonts);
        }
    }

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let mut core = env::current_exe()?;
        core.set_file_name(format!("easytier-core{}", env::consts::EXE_SUFFIX));
        let error = (!core.is_file()).then(|| "请将 easytier-core 放在本程序旁边".into());
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([460.0, 360.0]),
            ..Default::default()
        };
        eframe::run_native(
            "EasyTier UI",
            options,
            Box::new(move |cc| {
                load_font(&cc.egui_ctx);
                Ok(Box::new(App {
                    connection: Connection::new(core),
                    profile: None,
                    name: String::new(),
                    password: String::new(),
                    peer: String::new(),
                    error,
                }))
            }),
        )
        .map_err(|e| io::Error::other(e.to_string()))?;
        Ok(())
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    desktop::run()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn main() -> std::process::ExitCode {
    eprintln!("The desktop app supports Windows and macOS.");
    std::process::ExitCode::FAILURE
}
