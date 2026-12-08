//! Native NSSlider rows for the menu-bar volume controls.
//!
//! Muda does not expose custom menu-item views, but it does hand out the
//! underlying NSMenu, so the rows are added directly through AppKit.

use std::sync::Arc;

use anyhow::{Result, anyhow};
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSMenu, NSMenuItem, NSSlider, NSTextField, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};
use tray_icon::menu::{ContextMenu, Menu};

use crate::engine::Controls;

const ROW_WIDTH: f64 = 252.0;
const ROW_HEIGHT: f64 = 26.0;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Arc<Controls>]
    pub struct VolumeTarget;

    impl VolumeTarget {
        #[unsafe(method(volumeChanged:))]
        fn volume_changed(&self, sender: &NSSlider) {
            apply_volume(self.ivars(), sender.tag(), sender.doubleValue());
        }
    }
);

impl VolumeTarget {
    fn new(mtm: MainThreadMarker, controls: Arc<Controls>) -> Retained<Self> {
        let this = mtm.alloc().set_ivars(controls);
        unsafe { msg_send![super(this), init] }
    }
}

/// Add labelled slider rows to `menu` and return handles for syncing them.
pub fn install(menu: &Menu, controls: Arc<Controls>) -> Result<VolumeSliders> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| anyhow!("menu sliders created off the main thread"))?;
    let target = VolumeTarget::new(mtm, controls.clone());

    let menu_ptr = menu.ns_menu();
    if menu_ptr.is_null() {
        return Err(anyhow!("the menu has no native NSMenu"));
    }
    let menu: &NSMenu = unsafe { &*menu_ptr.cast::<NSMenu>() };
    // Without this, AppKit may disable view-only items because they have no
    // action of their own.
    menu.setAutoenablesItems(false);

    let rows = [
        ("Noise", controls.noise_volume()),
        ("Beats", controls.beat_volume()),
        ("Master", controls.master_volume()),
    ];
    let mut sliders = Vec::with_capacity(rows.len());

    for (tag, (name, value)) in rows.iter().enumerate() {
        let row = NSView::new(mtm);
        row.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(ROW_WIDTH, ROW_HEIGHT),
        ));

        let label = NSTextField::labelWithString(&NSString::from_str(name), mtm);
        label.setFrame(NSRect::new(
            NSPoint::new(12.0, 4.0),
            NSSize::new(60.0, 18.0),
        ));

        let slider = NSSlider::new(mtm);
        slider.setFrame(NSRect::new(
            NSPoint::new(74.0, 2.0),
            NSSize::new(166.0, 22.0),
        ));
        slider.setMinValue(0.0);
        slider.setMaxValue(100.0);
        slider.setDoubleValue(*value as f64);
        slider.setContinuous(true);
        slider.setTag(tag as isize);
        unsafe {
            slider.setTarget(Some(&target));
            slider.setAction(Some(sel!(volumeChanged:)));
        }

        row.addSubview(&label);
        row.addSubview(&slider);

        let item = NSMenuItem::new(mtm);
        item.setEnabled(true);
        item.setView(Some(&row));
        menu.addItem(&item);
        sliders.push(slider);
    }

    let sliders: [Retained<NSSlider>; 3] = sliders
        .try_into()
        .map_err(|_| anyhow!("expected three volume sliders"))?;

    Ok(VolumeSliders {
        _target: target,
        sliders,
    })
}

pub struct VolumeSliders {
    _target: Retained<VolumeTarget>,
    sliders: [Retained<NSSlider>; 3],
}

impl VolumeSliders {
    pub fn sync(&self, controls: &Controls) {
        self.sliders[0].setDoubleValue(controls.noise_volume() as f64);
        self.sliders[1].setDoubleValue(controls.beat_volume() as f64);
        self.sliders[2].setDoubleValue(controls.master_volume() as f64);
    }
}

fn apply_volume(controls: &Controls, tag: isize, value: f64) {
    let value = value.round().clamp(0.0, 100.0) as u8;
    match tag {
        0 => controls.set_noise_volume(value),
        1 => controls.set_beat_volume(value),
        2 => controls.set_master_volume(value),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_map_to_the_right_controls_and_clamp() {
        let controls = Controls::default();

        apply_volume(&controls, 0, 42.4);
        apply_volume(&controls, 1, 7.6);
        apply_volume(&controls, 2, 120.0);
        assert_eq!(controls.noise_volume(), 42);
        assert_eq!(controls.beat_volume(), 8);
        assert_eq!(controls.master_volume(), 100);

        apply_volume(&controls, 2, -10.0);
        apply_volume(&controls, 99, 50.0);
        assert_eq!(controls.master_volume(), 0);
    }
}
