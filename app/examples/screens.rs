//! Draws every screen, or those named after the folder, in light and dark into PNG files, without
//! opening any USB device.

use std::path::PathBuf;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use spare_dongle_app::window::Window;
use spare_dongle_desktop::page;
use spare_dongle_desktop::testing::{Drawing, drawing_named, drawings};

/// The window's size at first, and the smallest it can have.
const SIZES: [(&str, i32, i32); 2] = [("", 460, 620), ("-small", 360, 360)];

fn main() -> glib::ExitCode {
    // GLib would go on without the drawing that failed.
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        report(panic);
        std::process::exit(1);
    }));
    let Some(folder) = std::env::args_os().nth(1).map(PathBuf::from) else {
        return glib::ExitCode::FAILURE;
    };
    let only: Vec<String> = std::env::args().skip(2).collect();
    if let Some(name) = only.iter().find(|name| drawing_named(name).is_none()) {
        panic!("no page is named {name}");
    }
    let app = adw::Application::builder()
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        let (app, folder, only) = (app.clone(), folder.clone(), only.clone());
        let held = app.hold();
        glib::spawn_future_local(async move {
            std::fs::create_dir_all(&folder).unwrap();
            if let Some(settings) = gtk::Settings::default() {
                settings.set_gtk_enable_animations(false);
            }
            for (color, scheme) in [
                ("light", adw::ColorScheme::ForceLight),
                ("dark", adw::ColorScheme::ForceDark),
            ] {
                adw::StyleManager::default().set_color_scheme(scheme);
                let wanted = |d: &Drawing| only.is_empty() || only.contains(&d.name);
                for drawing in drawings().into_iter().filter(wanted) {
                    for (size, width, height) in SIZES {
                        let file = format!("{}{size}-{color}.png", drawing.name);
                        draw(&app, &drawing, (width, height), folder.join(file)).await;
                    }
                }
            }
            drop(held);
        });
    });
    app.run_with_args::<&str>(&[])
}

async fn draw(app: &adw::Application, drawing: &Drawing, size: (i32, i32), file: PathBuf) {
    let window = Window::new(app, |_| {});
    let widget = window.widget();
    widget.set_default_size(size.0, size.1);
    window.present();
    window.show_unopened(drawing.unopened);
    for screen in &drawing.screens {
        window.show(screen, drawing.goes_back);
        drawn(widget).await;
    }
    for (opened, label) in [
        (drawing.details, page::SHOW_DETAILS),
        (drawing.command, page::USE_TERMINAL),
    ] {
        if opened {
            let button = button(widget.upcast_ref(), label).expect("nothing to open");
            button.emit_clicked();
            drawn(widget).await;
        }
    }
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let (width, height) = (paintable.intrinsic_width(), paintable.intrinsic_height());
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, width.into(), height.into());
    let node = snapshot.to_node().expect("the window drew nothing");
    let renderer = widget.renderer().expect("the window is not shown");
    let texture = renderer.render_texture(node, None);
    texture.save_to_png(file).unwrap();
    // The writing page refuses to be closed.
    widget.destroy();
}

/// Waits for two whole frames, since a page's size settles in the first.
async fn drawn(widget: &adw::ApplicationWindow) {
    let clock = widget.frame_clock().expect("the window is not shown");
    let until = clock.frame_counter() + 2;
    for _ in 0..500 {
        if clock.frame_counter() >= until {
            return;
        }
        widget.queue_draw();
        glib::timeout_future(Duration::from_millis(10)).await;
    }
    panic!("the window is not drawn");
}

fn button(widget: &gtk::Widget, label: &str) -> Option<gtk::Button> {
    let shown = widget.downcast_ref::<gtk::Label>();
    if shown.is_some_and(|l| l.label() == label) {
        return widget.ancestor(gtk::Button::static_type())?.downcast().ok();
    }
    let mut child = widget.first_child();
    while let Some(at) = child {
        if let Some(found) = button(&at, label) {
            return Some(found);
        }
        child = at.next_sibling();
    }
    None
}
