//! The window buttons in the title bar that tao gives its windows under Wayland.
//!
//! tao asks GTK for minimize, maximize and close, but the desktop's GTK theme draws them. KDE's Breeze
//! hides GTK's icons and shows images instead, which KDE makes from the user's window decoration; for
//! some decorations (Plastik is one) it makes them blank, and the buttons are there but cannot be
//! seen. ion puts its own three buttons in the same title bar and draws their signs itself, in the
//! theme's text colour. Under X11 the desktop draws the title bar, and there is nothing to do.
//!
//! This is for tao before 0.36, which no longer makes its own title bar (tauri-apps/tao#1218). With a
//! later tao this finds nothing to change: on that upgrade, check the buttons and delete this module.

use gtk::prelude::*;
use gtk::{cairo, glib};

/// The side of a button's sign, in logical pixels.
const SIGN: i32 = 16;

#[derive(Clone, Copy)]
enum Sign {
    Minimize,
    Maximize,
    Close,
}

/// Replaces the theme's window buttons with ion's own. Call it on the main thread.
pub fn show_window_buttons<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) {
    let Ok(window) = window.gtk_window() else {
        return;
    };
    // tao's title bar is a HeaderBar in an EventBox; without one, the desktop draws the title bar.
    let Some(event_box) = window
        .titlebar()
        .and_then(|bar| bar.downcast::<gtk::EventBox>().ok())
    else {
        return;
    };
    let Some(header) = event_box
        .child()
        .and_then(|bar| bar.downcast::<gtk::HeaderBar>().ok())
    else {
        return;
    };
    header.set_show_close_button(false);
    // tao puts the event box above its child, where a press may never reach a button of a window that
    // started hidden (tauri-apps/tao#1055).
    event_box.set_above_child(false);

    // pack_end fills from the right edge inwards.
    let close = button(&window, Sign::Close);
    close.connect_clicked(on(&window, |window| window.close()));
    header.pack_end(&close);

    let maximize = button(&window, Sign::Maximize);
    maximize.connect_clicked(on(&window, |window| {
        if window.is_maximized() {
            window.unmaximize();
        } else {
            window.maximize();
        }
    }));
    let restores = maximize.downgrade();
    window.connect_is_maximized_notify(move |window| {
        if let Some(button) = restores.upgrade() {
            name(&button, label(Sign::Maximize, window.is_maximized()));
            button.queue_draw();
        }
    });
    header.pack_end(&maximize);

    let minimize = button(&window, Sign::Minimize);
    minimize.connect_clicked(on(&window, |window| window.iconify()));
    header.pack_end(&minimize);
}

/// A click handler that does not keep the window alive.
fn on(
    window: &gtk::ApplicationWindow,
    act: impl Fn(&gtk::ApplicationWindow) + 'static,
) -> impl Fn(&gtk::Button) + 'static {
    let window = window.downgrade();
    move |_| {
        if let Some(window) = window.upgrade() {
            act(&window);
        }
    }
}

fn label(sign: Sign, maximized: bool) -> &'static str {
    match sign {
        Sign::Minimize => "Minimize",
        Sign::Maximize if maximized => "Restore",
        Sign::Maximize => "Maximize",
        Sign::Close => "Close",
    }
}

fn name(button: &gtk::Button, text: &str) {
    button.set_tooltip_text(Some(text));
    if let Some(accessible) = button.accessible() {
        gtk::atk::prelude::AtkObjectExt::set_name(&accessible, text);
    }
}

fn button(window: &gtk::ApplicationWindow, sign: Sign) -> gtk::Button {
    let area = gtk::DrawingArea::new();
    area.set_size_request(SIGN, SIGN);
    // Keeps the square in the middle of a button that a theme makes larger.
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    let maximized = window.is_maximized();
    let window = window.downgrade();
    area.connect_draw(move |area, cr| {
        let maximized = window.upgrade().is_some_and(|w| w.is_maximized());
        let color = area.style_context().color(area.state_flags());
        cr.set_source_rgba(color.red(), color.green(), color.blue(), color.alpha());
        // A failed stroke leaves the sign out; the button still works.
        let _ = draw(cr, sign, maximized);
        glib::Propagation::Proceed
    });

    let button = gtk::Button::new();
    button.set_relief(gtk::ReliefStyle::None);
    button.set_valign(gtk::Align::Center);
    // Like the buttons it replaces, Tab skips it.
    button.set_can_focus(false);
    name(&button, label(sign, maximized));
    button.add(&area);
    button.show_all();
    button
}

/// Draws a sign within its SIGN x SIGN square.
fn draw(cr: &cairo::Context, sign: Sign, maximized: bool) -> Result<(), cairo::Error> {
    cr.set_line_width(1.25);
    match sign {
        Sign::Minimize => {
            cr.move_to(3.5, 8.5);
            cr.line_to(12.5, 8.5);
        }
        Sign::Maximize if maximized => {
            cr.rectangle(3.5, 5.5, 7.0, 7.0);
            cr.move_to(5.5, 5.5);
            cr.line_to(5.5, 3.5);
            cr.line_to(12.5, 3.5);
            cr.line_to(12.5, 10.5);
            cr.line_to(10.5, 10.5);
        }
        Sign::Maximize => cr.rectangle(3.5, 3.5, 9.0, 9.0),
        Sign::Close => {
            cr.move_to(3.5, 3.5);
            cr.line_to(12.5, 12.5);
            cr.move_to(12.5, 3.5);
            cr.line_to(3.5, 12.5);
        }
    }
    cr.stroke()
}
