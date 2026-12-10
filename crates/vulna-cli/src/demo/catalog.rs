//! What the demo API serves: a handful of items, each with a drawing.

use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct Item {
    pub(crate) id: u32,
    pub(crate) name: &'static str,
    pub(crate) price_cents: u32,
    pub(crate) summary: &'static str,
    pub(crate) stock: u32,
}

pub(crate) static ITEMS: [Item; 8] = [
    Item {
        id: 1,
        name: "Orbit lamp",
        price_cents: 4800,
        summary: "A desk lamp with a ring that turns.",
        stock: 14,
    },
    Item {
        id: 2,
        name: "Grid notebook",
        price_cents: 1600,
        summary: "Dotted pages, a hard cover, 192 sheets.",
        stock: 60,
    },
    Item {
        id: 3,
        name: "Wave speaker",
        price_cents: 8900,
        summary: "A small speaker for a desk or a shelf.",
        stock: 7,
    },
    Item {
        id: 4,
        name: "Arc chair",
        price_cents: 21500,
        summary: "Bent ash wood and a woven seat.",
        stock: 3,
    },
    Item {
        id: 5,
        name: "Prism glass",
        price_cents: 2400,
        summary: "A heavy tumbler with a faceted base.",
        stock: 38,
    },
    Item {
        id: 6,
        name: "Loop cable",
        price_cents: 1200,
        summary: "Two metres of braided USB-C.",
        stock: 120,
    },
    Item {
        id: 7,
        name: "Node clock",
        price_cents: 6400,
        summary: "A wall clock with no numbers.",
        stock: 11,
    },
    Item {
        id: 8,
        name: "Pulse band",
        price_cents: 3900,
        summary: "A strap that counts your steps.",
        stock: 26,
    },
];

pub(crate) fn item(id: u32) -> Option<&'static Item> {
    ITEMS.iter().find(|item| item.id == id)
}

/// The item as the list shows it, with where its image is.
#[derive(Debug, Serialize)]
pub(crate) struct Listed {
    #[serde(flatten)]
    pub(crate) item: &'static Item,
    pub(crate) image: String,
}

impl Listed {
    pub(crate) fn new(item: &'static Item) -> Self {
        Self {
            item,
            image: format!("/api/images/{}.svg", item.id),
        }
    }
}

const ACCENT: &str = "#72e6ee";
const DEEP: &str = "#3f8c98";

/// A line drawing of the item, in the panel's colours.
pub(crate) fn image(id: u32) -> Option<String> {
    let shape = match id {
        1 => format!(
            r#"<circle cx="120" cy="88" r="26" fill="none" stroke="{ACCENT}" stroke-width="2"/><ellipse cx="120" cy="88" rx="58" ry="20" fill="none" stroke="{DEEP}" stroke-width="1.5" transform="rotate(-18 120 88)"/><circle cx="170" cy="70" r="4" fill="{ACCENT}"/><line x1="120" y1="114" x2="120" y2="146" stroke="{DEEP}" stroke-width="2"/><line x1="96" y1="148" x2="144" y2="148" stroke="{ACCENT}" stroke-width="2"/>"#
        ),
        2 => {
            let mut dots = String::new();
            for row in 0..5 {
                for col in 0..6 {
                    let _ = std::fmt::Write::write_fmt(
                        &mut dots,
                        format_args!(
                            r#"<circle cx="{}" cy="{}" r="1.6" fill="{DEEP}"/>"#,
                            88 + col * 14,
                            58 + row * 16
                        ),
                    );
                }
            }
            format!(
                r#"<rect x="76" y="40" width="96" height="104" fill="none" stroke="{ACCENT}" stroke-width="2"/><line x1="84" y1="40" x2="84" y2="144" stroke="{DEEP}" stroke-width="1.5"/>{dots}"#
            )
        }
        3 => format!(
            r#"<rect x="92" y="44" width="56" height="96" rx="4" fill="none" stroke="{ACCENT}" stroke-width="2"/><circle cx="120" cy="108" r="18" fill="none" stroke="{ACCENT}" stroke-width="2"/><circle cx="120" cy="108" r="6" fill="{DEEP}"/><circle cx="120" cy="64" r="6" fill="none" stroke="{DEEP}" stroke-width="1.5"/><path d="M160 80 q10 12 0 24 M172 72 q18 20 0 40" fill="none" stroke="{DEEP}" stroke-width="1.5"/>"#
        ),
        4 => format!(
            r#"<path d="M84 140 V84 Q84 52 120 52 Q156 52 156 84 V140" fill="none" stroke="{ACCENT}" stroke-width="2"/><line x1="78" y1="108" x2="162" y2="108" stroke="{ACCENT}" stroke-width="2"/><path d="M90 108 V146 M150 108 V146" stroke="{DEEP}" stroke-width="2"/>"#
        ),
        5 => format!(
            r#"<path d="M120 42 L164 140 H76 Z" fill="none" stroke="{ACCENT}" stroke-width="2"/><path d="M120 42 L132 140 M120 42 L104 140" stroke="{DEEP}" stroke-width="1.5"/><line x1="40" y1="96" x2="98" y2="96" stroke="{DEEP}" stroke-width="1.5"/><path d="M146 100 L200 84 M148 106 L200 104 M150 112 L200 124" stroke="{ACCENT}" stroke-width="1.5"/>"#
        ),
        6 => format!(
            r#"<path d="M48 120 C48 60 112 60 112 92 C112 124 72 124 72 92 C72 52 168 52 168 92 C168 124 128 124 128 92 C128 60 192 60 192 120" fill="none" stroke="{ACCENT}" stroke-width="2"/><rect x="40" y="118" width="16" height="22" fill="none" stroke="{DEEP}" stroke-width="1.5"/><rect x="184" y="118" width="16" height="22" fill="none" stroke="{DEEP}" stroke-width="1.5"/>"#
        ),
        7 => format!(
            r#"<circle cx="120" cy="92" r="52" fill="none" stroke="{ACCENT}" stroke-width="2"/><circle cx="120" cy="92" r="3" fill="{ACCENT}"/><line x1="120" y1="92" x2="120" y2="56" stroke="{ACCENT}" stroke-width="2"/><line x1="120" y1="92" x2="146" y2="104" stroke="{DEEP}" stroke-width="2"/><circle cx="120" cy="40" r="3" fill="{DEEP}"/><circle cx="172" cy="92" r="3" fill="{DEEP}"/><circle cx="120" cy="144" r="3" fill="{DEEP}"/><circle cx="68" cy="92" r="3" fill="{DEEP}"/>"#
        ),
        8 => format!(
            r#"<path d="M36 96 H88 L100 64 L116 132 L132 52 L146 112 L156 96 H204" fill="none" stroke="{ACCENT}" stroke-width="2" stroke-linejoin="round"/><rect x="72" y="40" width="96" height="112" rx="20" fill="none" stroke="{DEEP}" stroke-width="1.5"/>"#
        ),
        _ => return None,
    };
    Some(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 180" width="240" height="180"><rect width="240" height="180" fill="#17181e"/><path d="M0 30 H240 M0 150 H240 M30 0 V180 M210 0 V180" stroke="#24252c" stroke-width="1"/>{shape}</svg>"##
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_has_an_image_and_a_unique_id() {
        for (i, item) in ITEMS.iter().enumerate() {
            assert!(image(item.id).is_some_and(|svg| svg.starts_with("<svg")));
            assert!(ITEMS[..i].iter().all(|other| other.id != item.id));
        }
        assert!(image(0).is_none());
        assert!(image(99).is_none());
    }
}
