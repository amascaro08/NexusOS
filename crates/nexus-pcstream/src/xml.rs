// NexusOS — GPL-3.0-only.
//! Bounded XML for Sunshine host control. No DTD/entity declarations, duplicate
//! critical fields, recursive unbounded trees or raw response logging.
use quick_xml::{Reader, events::Event};
#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("PC service response is malformed or exceeds its limits")]
pub struct Error;
pub struct Node {
    name: String,
    text: String,
    children: Vec<Node>,
}
pub struct Document {
    pub status: u16,
    root: Node,
}
impl Node {
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn field(&self, name: &str) -> Result<Option<&str>, Error> {
        let mut children = self.children.iter().filter(|child| child.name == name);
        let first = children.next();
        if children.next().is_some() || first.is_some_and(|node| !node.children.is_empty()) {
            return Err(Error);
        }
        Ok(first.map(|node| node.text.trim()))
    }
}
impl Document {
    pub fn field(&self, name: &str) -> Result<Option<&str>, Error> {
        self.root.field(name)
    }
    pub fn apps(&self) -> Result<Vec<&Node>, Error> {
        let apps: Vec<_> = self
            .root
            .children
            .iter()
            .filter(|node| node.name == "App")
            .collect();
        if apps.len() > 512 {
            return Err(Error);
        }
        Ok(apps)
    }
}
pub fn parse(bytes: &[u8]) -> Result<Document, Error> {
    if bytes.is_empty() || bytes.len() > 1024 * 1024 {
        return Err(Error);
    }
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(false);
    let mut stack = Vec::<Node>::new();
    let mut root = None;
    let mut status = None;
    let mut nodes = 0usize;
    let mut buffer = Vec::new();
    loop {
        let event = reader.read_event_into(&mut buffer).map_err(|_| Error)?;
        let empty = matches!(&event, Event::Empty(_));
        match event {
            Event::Start(start) | Event::Empty(start) => {
                let name = std::str::from_utf8(start.name().as_ref())
                    .map_err(|_| Error)?
                    .to_owned();
                if name.is_empty()
                    || name.len() > 64
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    || stack.len() >= 8
                    || nodes >= 4096
                {
                    return Err(Error);
                }
                nodes += 1;
                // Host control uses very few attributes. Bound them on every
                // element, including unknown nested fields, before building nodes.
                for (index, attribute) in start.attributes().enumerate() {
                    let attribute = attribute.map_err(|_| Error)?;
                    if index >= 16
                        || attribute.key.as_ref().len() > 64
                        || attribute.value.len() > 1024
                    {
                        return Err(Error);
                    }
                }
                if stack.is_empty() {
                    if root.is_some() || name != "root" {
                        return Err(Error);
                    }
                    for attribute in start.attributes() {
                        let attribute = attribute.map_err(|_| Error)?;
                        if attribute.key.as_ref() == b"status_code" {
                            if status.is_some() || attribute.value.len() > 3 {
                                return Err(Error);
                            }
                            status = Some(
                                std::str::from_utf8(&attribute.value)
                                    .map_err(|_| Error)?
                                    .parse::<u16>()
                                    .map_err(|_| Error)?,
                            );
                        }
                    }
                }
                let node = Node {
                    name,
                    text: String::new(),
                    children: Vec::new(),
                };
                if empty {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(node);
                    } else {
                        root = Some(node);
                    }
                } else {
                    stack.push(node);
                }
            }
            Event::End(_) => {
                let node = stack.pop().ok_or(Error)?;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else if root.replace(node).is_some() {
                    return Err(Error);
                }
            }
            Event::Text(text) => {
                let decoded = text.decode().map_err(|_| Error)?;
                let text = quick_xml::escape::unescape(&decoded).map_err(|_| Error)?;
                if let Some(node) = stack.last_mut() {
                    if node.text.len() + text.len() > 16384 {
                        return Err(Error);
                    }
                    node.text.push_str(&text);
                } else if !text.trim().is_empty() {
                    return Err(Error);
                }
            }
            Event::CData(data) => {
                let text = data.decode().map_err(|_| Error)?;
                let node = stack.last_mut().ok_or(Error)?;
                if node.text.len() + text.len() > 16384 {
                    return Err(Error);
                }
                node.text.push_str(&text);
            }
            Event::GeneralRef(reference) => {
                let name = reference.decode().map_err(|_| Error)?;
                if name.len() > 16 {
                    return Err(Error);
                }
                let escaped = format!("&{name};");
                let text = quick_xml::escape::unescape(&escaped).map_err(|_| Error)?;
                let node = stack.last_mut().ok_or(Error)?;
                if node.text.len() + text.len() > 16384 {
                    return Err(Error);
                }
                node.text.push_str(&text);
            }
            Event::DocType(_) => return Err(Error),
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }
    if !stack.is_empty() {
        return Err(Error);
    }
    let status = status
        .filter(|code| (100..=599).contains(code))
        .ok_or(Error)?;
    Ok(Document {
        status,
        root: root.ok_or(Error)?,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_host_and_app_fields_decode_standard_entities_without_guessing_missing_values() {
        let document=parse(br#"<?xml version="1.0"?><root status_code="200"><appversion>7.1.431.-1</appversion><App><ID>1</ID><AppTitle>Game &amp; Desktop</AppTitle></App><App><ID>2</ID><AppTitle><![CDATA[Other <game>]]></AppTitle></App></root>"#).unwrap();
        assert_eq!(document.status, 200);
        assert_eq!(document.field("appversion").unwrap(), Some("7.1.431.-1"));
        let apps = document.apps().unwrap();
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].field("AppTitle").unwrap(), Some("Game & Desktop"));
        assert_eq!(apps[1].field("AppTitle").unwrap(), Some("Other <game>"));
        assert!(document.field("missing").unwrap().is_none());
    }
    #[test]
    fn ambiguous_fields_external_entities_depth_and_oversize_data_are_rejected() {
        let duplicate =
            parse(br#"<root status_code="200"><appid>1</appid><appid>2</appid></root>"#).unwrap();
        assert!(duplicate.field("appid").is_err());
        for bytes in [b"<root/>".as_slice(),br#"<root status_code="200"><!DOCTYPE root></root>"#,br#"<!DOCTYPE root [<!ENTITY x SYSTEM "file:///secret">]><root status_code="200"><name>&x;</name></root>"#,br#"<root status_code="200"><a></b></root>"#,br#"<root status_code="200"/><root status_code="200"/>"#] {assert!(parse(bytes).is_err());}
        assert!(parse(&vec![b'x'; 1024 * 1024 + 1]).is_err());
        assert!(
            parse(
                format!(
                    r#"<root status_code="200">{}</root>"#,
                    "<a>".repeat(10) + &"</a>".repeat(10)
                )
                .as_bytes()
            )
            .is_err()
        );
    }
}
