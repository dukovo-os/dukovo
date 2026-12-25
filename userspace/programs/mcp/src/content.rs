// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What results are made of, as more than one part of MCP writes it: the
//! server's own name, icons and blocks of content.

use base64::Engine as _;
use serde_json::{Map, Value, json};

use crate::prompt::Role;
use crate::resource::{Contents, Resource};

/// Which background an icon is drawn for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    /// A light background.
    Light,
    /// A dark background.
    Dark,
}

/// An icon, which a client shows beside what it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
    /// Where it is, such as a `data:` URI.
    pub src: String,
    /// Its media type.
    pub mime_type: Option<String>,
    /// The sizes it is drawn at, such as `48x48`, or `any`.
    pub sizes: Vec<String>,
    /// The background it is for, when it is for one.
    pub theme: Option<Theme>,
}

impl Icon {
    /// The icon as JSON.
    fn json(&self) -> Value {
        let mut icon = json!({ "src": self.src });
        if let Some(mime_type) = &self.mime_type {
            icon["mimeType"] = mime_type.as_str().into();
        }
        if !self.sizes.is_empty() {
            icon["sizes"] = self.sizes.clone().into();
        }
        if let Some(theme) = self.theme {
            icon["theme"] = match theme {
                Theme::Light => "light".into(),
                Theme::Dark => "dark".into(),
            };
        }
        icon
    }
}

/// Puts `icons` into `object` under `icons`, when there is one.
pub(crate) fn put_icons(object: &mut Value, icons: &[Icon]) {
    if !icons.is_empty() {
        object["icons"] = icons.iter().map(Icon::json).collect();
    }
}

/// Puts `text` into `object` under `key`, when there is some.
pub(crate) fn put_text(object: &mut Value, key: &str, text: Option<&str>) {
    if let Some(text) = text {
        object[key] = text.into();
    }
}

/// Puts into `object`'s annotations whom it is for, when that is said.
pub(crate) fn put_audience(object: &mut Value, audience: &[Role]) {
    if !audience.is_empty() {
        let roles: Vec<&str> = audience.iter().map(|role| role.word()).collect();
        object["annotations"] = json!({ "audience": roles });
    }
}

/// How a server names itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Implementation {
    /// The name a program reads.
    pub name: String,
    /// The name a person reads.
    pub title: Option<String>,
    /// The server's version.
    pub version: String,
    /// Its icons.
    pub icons: Vec<Icon>,
}

impl Implementation {
    /// The description as JSON.
    pub(crate) fn json(&self) -> Value {
        let mut object = json!({ "name": self.name, "version": self.version });
        put_text(&mut object, "title", self.title.as_deref());
        put_icons(&mut object, &self.icons);
        object
    }
}

/// One block of a result's content.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Text.
    Text(String),
    /// A picture, which every revision has.
    Image {
        /// Its media type, such as `image/png`.
        mime_type: String,
        /// The bytes of its file, which go out in base64.
        bytes: Vec<u8>,
    },
    /// A link to a resource the client may read. Revisions before
    /// 2025-06-18 have no such block, and it is left out of what their
    /// clients get, so what a client must know is in another block too.
    Link(Resource),
    /// A resource's content, given with the result.
    Embedded(Contents),
}

impl Block {
    /// The block as JSON.
    pub(crate) fn json(&self) -> Value {
        match self {
            Block::Text(text) => json!({ "type": "text", "text": text }),
            Block::Image { mime_type, bytes } => {
                let coded = base64::engine::general_purpose::STANDARD.encode(bytes);
                json!({ "type": "image", "data": coded, "mimeType": mime_type })
            }
            Block::Link(resource) => {
                let mut link = resource.json();
                link["type"] = "resource_link".into();
                link
            }
            Block::Embedded(contents) => {
                let mut block = Map::new();
                block.insert("type".into(), "resource".into());
                block.insert("resource".into(), contents.json());
                Value::Object(block)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_goes_out_in_base64_with_its_type() {
        let picture = Block::Image { mime_type: "image/png".into(), bytes: vec![0x89, b'P', 0xff] };
        assert_eq!(
            picture.json(),
            json!({ "type": "image", "data": "iVD/", "mimeType": "image/png" })
        );
    }
}
