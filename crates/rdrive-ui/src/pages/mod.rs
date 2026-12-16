pub mod build_redirect;
pub mod cache;
pub mod clouds;
pub mod explorer;
pub mod modals;
pub mod settings;
pub mod sync;
pub mod transfers;

use crate::viewmodel::{Page, ViewModel};
use eframe::egui;
use rdrive_core::UiAction;

pub fn draw_page(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    match vm.page {
        Page::Clouds => clouds::draw(ui, vm, actions),
        Page::Explorer => explorer::draw(ui, vm, actions),
        Page::Transfers => transfers::draw(ui, vm, actions),
        Page::Sync => sync::draw(ui, vm, actions),
        Page::Cache => cache::draw(ui, vm, actions),
        Page::Settings => settings::draw(ui, vm, actions),
    }
}

pub fn draw_modals(ctx: &egui::Context, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    modals::draw(ctx, vm, actions);
}
