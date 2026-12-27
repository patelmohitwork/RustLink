use egui::{Color32, FontFamily, FontId, RichText};

// Standard Segoe Fluent Icons / Segoe MDL2 private-use codepoints
pub const MESSAGE: &str = "\u{E8BD}";
pub const PHONE: &str = "\u{E717}";
pub const PHOTO: &str = "\u{EB9F}";
pub const APPS: &str = "\u{E71D}";
pub const CONTACT: &str = "\u{E77B}";
pub const SETTINGS: &str = "\u{E713}";
pub const HELP: &str = "\u{E897}";
pub const ADD: &str = "\u{E710}";
#[allow(dead_code)]
pub const SEARCH: &str = "\u{E721}";
pub const SEND: &str = "\u{E724}";
pub const ATTACH: &str = "\u{E723}";
#[allow(dead_code)]
pub const PIN: &str = "\u{E718}";
pub const DELETE: &str = "\u{E74D}";
#[allow(dead_code)]
pub const CHECK: &str = "\u{E73E}";
pub const CLOSE: &str = "\u{E711}";
#[allow(dead_code)]
pub const MORE: &str = "\u{E712}";
pub const BACK: &str = "\u{E72B}";
pub const REFRESH: &str = "\u{E72C}";
pub const WIFI: &str = "\u{E701}";
pub const BLUETOOTH: &str = "\u{E702}";
#[allow(dead_code)]
pub const BATTERY: &str = "\u{E850}";
#[allow(dead_code)]
pub const CHARGING: &str = "\u{E83E}";
pub const DND: &str = "\u{E708}";
pub const VOLUME_ON: &str = "\u{E767}";
pub const VOLUME_MUTE: &str = "\u{E74F}";
pub const VIBRATE: &str = "\u{E877}";
pub const MUSIC: &str = "\u{E8D6}";
pub const PLAY: &str = "\u{E768}";
pub const PAUSE: &str = "\u{E769}";
pub const PREV: &str = "\u{E892}";
pub const NEXT: &str = "\u{E893}";
pub const BELL: &str = "\u{EA8F}";
pub const COPY: &str = "\u{E8C8}";
pub const SAVE: &str = "\u{E74E}";
pub const FOLDER: &str = "\u{E8B7}";
#[allow(dead_code)]
pub const SHARE: &str = "\u{E72D}";
pub const STAR: &str = "\u{E734}";
pub const STAR_FILL: &str = "\u{E735}";
pub const ROTATE: &str = "\u{E7AD}";
pub const ZOOM_IN: &str = "\u{E8A3}";
pub const ZOOM_OUT: &str = "\u{E71F}";
pub const QR: &str = "\u{ED14}";
pub const MOBILE: &str = "\u{E8EA}";
pub const GLOBE: &str = "\u{E774}";
#[allow(dead_code)]
pub const HOTSPOT: &str = "\u{E88A}";
pub const CLIPBOARD: &str = "\u{E77F}";
pub const DOWNLOAD: &str = "\u{E896}";
pub const UPLOAD: &str = "\u{E898}";
#[allow(dead_code)]
pub const KEYBOARD: &str = "\u{E765}";
pub const INFO: &str = "\u{E946}";
#[allow(dead_code)]
pub const SHIELD: &str = "\u{EA18}";
#[allow(dead_code)]
pub const HANGUP: &str = "\u{E778}";
#[allow(dead_code)]
pub const MIC: &str = "\u{E720}";
#[allow(dead_code)]
pub const MIC_OFF: &str = "\u{EC54}";
pub const CALL_IN: &str = "\u{E77E}";
pub const CALL_OUT: &str = "\u{E77A}";
pub const CALL_MISS: &str = "\u{E779}";
#[allow(dead_code)]
pub const OPEN_EXT: &str = "\u{E8A7}";
pub const CHEVRON_RIGHT: &str = "\u{E76C}";
pub const CHEVRON_LEFT: &str = "\u{E76B}";
pub const EMOJI: &str = "\u{E76E}";
pub const REPLY: &str = "\u{E97A}";
#[allow(dead_code)]
pub const CAKE: &str = "\u{E7A8}";

pub fn icon_text(glyph: &str, size: f32, color: Color32, has_fluent_icons: bool) -> RichText {
    if has_fluent_icons {
        RichText::new(glyph)
            .font(FontId::new(size, FontFamily::Name("icons".into())))
            .color(color)
    } else {
        let fallback = match glyph {
            MESSAGE => "MSG",
            PHONE => "TEL",
            PHOTO => "IMG",
            APPS => "APP",
            CONTACT => "USR",
            SETTINGS => "CFG",
            CLOSE => "X",
            ADD => "+",
            PLAY => ">",
            PAUSE => "||",
            PREV => "<<",
            NEXT => ">>",
            _ => "*",
        };
        RichText::new(fallback).size(size * 0.75).color(color)
    }
}
