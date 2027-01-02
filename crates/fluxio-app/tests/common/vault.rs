//! A vault for the tests, which leaves the one of the system alone.

use std::sync::{Arc, Mutex};

use fluxio_app::vault::{UsedVault, Vault};
use gpui_kit::{App, Task, TestAppContext};

/// A vault that lives as long as the test.
#[derive(Clone, Default)]
pub struct Drawer(pub Arc<Mutex<Vec<(String, String)>>>);

impl Drawer {
    /// What is kept, once this vault is the one in use.
    pub fn install(cx: &mut TestAppContext) -> Self {
        let drawer = Self::default();
        let used = UsedVault(Arc::new(drawer.clone()));
        cx.update(|cx| cx.set_global(used));
        drawer
    }

    pub fn secrets(&self) -> Vec<String> {
        let kept = self.0.lock().unwrap();
        kept.iter().map(|(_, secret)| secret.clone()).collect()
    }

    pub fn change_all(&self, secret: &str) {
        for (_, kept) in self.0.lock().unwrap().iter_mut() {
            *kept = secret.to_owned();
        }
    }
}

impl Vault for Drawer {
    fn is_there(&self, _: &App) -> Task<bool> {
        Task::ready(true)
    }

    fn read(&self, name: &str, _: &App) -> Task<Option<String>> {
        let kept = self.0.lock().unwrap();
        let found = kept.iter().find(|(known, _)| known == name);
        Task::ready(found.map(|(_, secret)| secret.clone()))
    }

    fn write(&self, name: &str, secret: &str, _: &App) -> Task<bool> {
        let mut kept = self.0.lock().unwrap();
        kept.retain(|(known, _)| known != name);
        kept.push((name.to_owned(), secret.to_owned()));
        Task::ready(true)
    }

    fn remove(&self, name: &str, _: &App) -> Task<()> {
        self.0.lock().unwrap().retain(|(known, _)| known != name);
        Task::ready(())
    }
}
