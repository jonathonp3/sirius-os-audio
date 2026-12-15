//! Shared StatusNotifierItem tray for Rigel and Bellatrix.

use std::sync::mpsc::Sender;

pub use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;
use ksni::Tray;

#[derive(Debug, Clone, Copy)]
pub enum Action {
    Show,
    Quit,
}

struct AppTray {
    id: String,
    title: String,
    icon: String,
    sender: Sender<Action>,
}

impl Tray for AppTray {
    fn id(&self) -> String {
        self.id.clone()
    }
    fn icon_name(&self) -> String {
        self.icon.clone()
    }
    fn title(&self) -> String {
        self.title.clone()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.sender.send(Action::Show);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let show = self.sender.clone();
        let quit = self.sender.clone();
        let title = self.title.clone();
        vec![
            StandardItem {
                label: format!("Show {title}"),
                icon_name: "window-new".into(),
                activate: Box::new(move |_| {
                    let _ = show.send(Action::Show);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: format!("Quit {title}"),
                icon_name: "application-exit".into(),
                activate: Box::new(move |_| {
                    let _ = quit.send(Action::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn spawn(id: &str, title: &str, icon: &str, sender: Sender<Action>) -> bool {
    let tray = AppTray {
        id: id.into(),
        title: title.into(),
        icon: icon.into(),
        sender,
    };
    match tray.spawn() {
        Ok(handle) => {
            // Keep the service alive for the application lifetime.
            std::mem::forget(handle);
            true
        }
        Err(_) => false,
    }
}

pub fn owned_daemon() -> bool {
    std::env::var("SIRIUS_AUDIO_SHUTDOWN_ON_QUIT")
        .ok()
        .as_deref()
        == Some("1")
}
