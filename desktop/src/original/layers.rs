use super::inherited;
use anyhow::{Result, ensure};
use lopdf::{Dictionary, Document, Object, ObjectId, content::Content};

// Tr survives BT/ET and content stream boundaries, and is saved by q/Q.
#[derive(Default)]
struct TextState {
    hidden: bool,
    stack: Vec<bool>,
    visible: bool,
}

impl TextState {
    fn clean(
        &mut self,
        pdf: &mut Document,
        id: ObjectId,
        resources: &mut Dictionary,
        forms: &mut Vec<ObjectId>,
    ) -> Result<Option<ObjectId>> {
        let bytes = pdf.get_object(id)?.as_stream()?.get_plain_content()?;
        let mut content = Content::decode_strict(&bytes)?;
        let mut changed = false;
        for op in &mut content.operations {
            match op.operator.as_str() {
                "q" => self.stack.push(self.hidden),
                "Q" => self.hidden = self.stack.pop().unwrap_or(false),
                "Tr" => {
                    self.hidden = op.operands.first().and_then(|n| n.as_float().ok()) == Some(3.)
                }
                "Tj" | "TJ" | "'" | "\"" => {
                    let Some(value) = op.operands.last_mut() else {
                        continue;
                    };
                    let has_text = |s: &Object| s.as_str().is_ok_and(|v| !v.is_empty());
                    if !has_text(value) && !value.as_array().is_ok_and(|a| a.iter().any(has_text)) {
                        continue;
                    }
                    if self.hidden {
                        // Retain quote operators' line movement and spacing.
                        *value = if op.operator == "TJ" {
                            Object::Array(vec![])
                        } else {
                            Object::string_literal("")
                        };
                        changed = true;
                    } else {
                        self.visible = true;
                    }
                }
                "Do" => {
                    let [Object::Name(name)] = op.operands.as_mut_slice() else {
                        continue;
                    };
                    let Ok(objects) = pdf.get_dict_in_dict(resources, b"XObject") else {
                        continue;
                    };
                    let Ok(form) = objects.get(name).and_then(Object::as_reference) else {
                        continue;
                    };
                    let source = pdf.get_object(form)?.as_stream()?;
                    if source.dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Form") {
                        continue;
                    }
                    // A shared form may also be painted with a different Tr.
                    // Leave the original and the other uses alone.
                    ensure!(!forms.contains(&form), "Recursive PDF form");
                    let mut inner = pdf
                        .get_dict_in_dict(&source.dict, b"Resources")
                        .unwrap_or(resources)
                        .clone();
                    let mut state = TextState {
                        hidden: self.hidden,
                        ..Default::default()
                    };
                    forms.push(form);
                    let cleaned = state.clean(pdf, form, &mut inner, forms)?;
                    forms.pop();
                    self.visible |= state.visible;
                    if let Some(new) = cleaned {
                        let mut objects = pdf.get_dict_in_dict(resources, b"XObject")?.clone();
                        while objects.has(name) {
                            name.push(b'_');
                        }
                        objects.set(name.clone(), new);
                        resources.set("XObject", objects);
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if !changed {
            return Ok(None);
        }
        let mut copy = pdf.get_object(id)?.as_stream()?.clone();
        if !forms.is_empty() {
            copy.dict.set("Resources", resources.clone());
        }
        let mut encoded = content.encode()?;
        encoded.push(b'\n');
        copy.set_plain_content(encoded);
        copy.compress()?;
        Ok(Some(pdf.add_object(copy)))
    }
}

pub(super) fn strip_ocr(pdf: &mut Document, page: ObjectId) -> Result<bool> {
    let mut state = TextState::default();
    let mut streams = pdf.get_page_contents(page);
    let mut resources = inherited(pdf, page, b"Resources")
        .and_then(|obj| obj.as_dict().ok())
        .cloned()
        .unwrap_or_default();
    let mut changed = false;
    for id in &mut streams {
        if let Some(new) = state.clean(pdf, *id, &mut resources, &mut vec![])? {
            *id = new;
            changed = true;
        }
    }
    if changed {
        let page = pdf.get_dictionary_mut(page)?;
        page.set(
            "Contents",
            streams.into_iter().map(Object::from).collect::<Vec<_>>(),
        );
        page.set("Resources", resources);
    }
    Ok(state.visible)
}
