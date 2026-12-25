//! The tools, as assistants see them, and the check of what they send.

use std::sync::LazyLock;

use serde_json::{Map, Value};

static TOOLS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("tools.json")).expect("tools.json is JSON"));

pub fn all() -> &'static Value {
    &TOOLS
}

pub fn find(name: &str) -> Option<&'static Value> {
    TOOLS.as_array()?.iter().find(|tool| tool["name"] == name)
}

/// The arguments as the editor gets them, or what is wrong with them.
pub fn check(tool: &Value, args: &Value) -> Result<Value, String> {
    checked("", &tool["inputSchema"], args)
}

/// Checks `value` against the part of JSON Schema that `tools.json` uses.
/// Models often write a number as text or the other way around: that passes.
fn checked(at: &str, schema: &Value, value: &Value) -> Result<Value, String> {
    let wrong = |what: String| Err(format!("`{at}` must be {what}"));
    match schema["type"].as_str().unwrap_or_default() {
        "object" => {
            let Some(given) = value.as_object() else {
                return wrong("an object".into());
            };
            fields(at, schema, given)
        }
        "array" => {
            let (least, most) = (limit(schema, "minItems"), limit(schema, "maxItems"));
            let Some(items) = value.as_array().filter(|items| (least..=most).contains(&(items.len() as f64))) else {
                return wrong(format!("a list of {least} to {most} items"));
            };
            let item = |(index, item)| checked(&format!("{at}[{index}]"), &schema["items"], item);
            items.iter().enumerate().map(item).collect()
        }
        "boolean" => match (value, value.as_str()) {
            (Value::Bool(_), _) => Ok(value.clone()),
            (_, Some("true")) => Ok(true.into()),
            (_, Some("false")) => Ok(false.into()),
            _ => wrong("true or false".into()),
        },
        "string" => {
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                _ => return wrong("text".into()),
            };
            if let Some(options) = schema["enum"].as_array() {
                let option = options.iter().find(|option| option.as_str().is_some_and(|o| o.eq_ignore_ascii_case(&text)));
                let list = || options.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
                return option.cloned().map_or_else(|| wrong(format!("one of: {}", list())), Ok);
            }
            // The only pattern there is.
            if schema["pattern"].is_string() {
                let digits = text.strip_prefix('#').unwrap_or_default();
                if digits.len() != 6 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
                    return wrong("a color like #FFD60A".into());
                }
                return Ok(text.into());
            }
            let (least, most) = (limit(schema, "minLength"), limit(schema, "maxLength"));
            if text.trim().is_empty() || !(least..=most).contains(&(text.chars().count() as f64)) {
                return wrong(format!("text of {least} to {most} characters"));
            }
            Ok(text.into())
        }
        kind => {
            let whole = kind == "integer";
            let (least, most) = (limit(schema, "minimum"), limit(schema, "maximum"));
            let read = value.as_str().and_then(|text| serde_json::from_str(text.trim()).ok());
            let number = read.as_ref().unwrap_or(value);
            let fits = |number: &f64| (least..=most).contains(number) && (!whole || number.fract() == 0.0);
            match number.as_f64().filter(fits) {
                Some(number) if whole => Ok((number as u64).into()),
                Some(_) => Ok(number.clone()),
                None => {
                    let what = if whole { "a whole number" } else { "a number" };
                    wrong(if most < BIGGEST { format!("{what} from {least} to {most}") } else { what.into() })
                }
            }
        }
    }
}

/// The biggest whole number that every JSON reader keeps exact.
const BIGGEST: f64 = 9_007_199_254_740_991.0;

fn limit(schema: &Value, name: &str) -> f64 {
    schema[name].as_f64().unwrap_or(if name.starts_with("min") { 0.0 } else { BIGGEST })
}

fn fields(at: &str, schema: &Value, given: &Map<String, Value>) -> Result<Value, String> {
    let path = |name: &str| if at.is_empty() { name.to_owned() } else { format!("{at}.{name}") };
    let known = schema["properties"].as_object();
    let mut fields = Map::new();
    for (name, value) in given.iter().filter(|(_, value)| !value.is_null()) {
        let Some(field) = known.and_then(|known| known.get(name)) else {
            let names: Vec<&str> = known.into_iter().flat_map(Map::keys).map(String::as_str).collect();
            let name: String = path(name).chars().take(80).collect();
            return Err(format!("There is no `{name}`. There is: {}", names.join(", ")));
        };
        fields.insert(name.clone(), checked(&path(name), field, value)?);
    }
    for name in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if !fields.contains_key(name) {
            return Err(format!("`{}` is missing", path(name)));
        }
    }
    Ok(fields.into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn checked(tool: &str, args: Value) -> Result<Value, String> {
        check(find(tool).unwrap(), &args)
    }

    /// Every property of every tool. A new one must be added here by someone
    /// who made sure it can't name a file or a folder.
    #[test]
    fn no_tool_takes_a_path() {
        fn walk(schema: &Value, names: &mut Vec<String>) {
            for (name, field) in schema["properties"].as_object().into_iter().flatten() {
                names.push(name.clone());
                walk(field, names);
                walk(&field["items"], names);
            }
        }
        let mut names = Vec::new();
        for tool in all().as_array().unwrap() {
            walk(&tool["inputSchema"], &mut names);
        }
        names.sort();
        names.dedup();
        let known = "at background bold changes color duration fill format from highlight_color id ids job keep \
                     language look music_tracks name page position preview quality ranges request resolution \
                     revision shortest size source template text to uppercase wait words";
        assert_eq!(names.join(" "), known);
    }

    #[test]
    fn tools_are_complete() {
        // The check above knows only these words of JSON Schema.
        fn known(schema: &Value) {
            let words = [
                "type", "description", "default", "properties", "required", "additionalProperties", "items", "minItems",
                "maxItems", "minLength", "maxLength", "minimum", "maximum", "enum", "pattern",
            ];
            for (word, value) in schema.as_object().unwrap() {
                assert!(words.contains(&word.as_str()), "{word}");
                assert!(word != "pattern" || value == "^#[0-9A-Fa-f]{6}$");
            }
            if schema["type"] == "object" {
                assert_eq!(schema["additionalProperties"], false);
            }
            if schema["default"] != Value::Null {
                assert_eq!(super::checked("", schema, &schema["default"]), Ok(schema["default"].clone()));
            }
            schema["properties"].as_object().into_iter().flatten().for_each(|(_, field)| known(field));
            schema.get("items").into_iter().for_each(known);
        }
        let tools = all().as_array().unwrap();
        assert_eq!(tools.len(), 13);
        for tool in tools {
            known(&tool["inputSchema"]);
            let hints = tool["annotations"].as_object().unwrap();
            assert_eq!(hints["openWorldHint"], false);
            let reads = ["get_project", "get_captions", "check_job"].contains(&tool["name"].as_str().unwrap());
            assert_eq!(hints["readOnlyHint"], reads);
            assert_eq!(hints.len(), 5);
        }
    }

    #[test]
    fn good_arguments_pass_as_they_are() {
        let args = json!({"request": "Corte", "revision": 3, "ranges": [{"from": 1.5, "to": 2}], "music_tracks": ["3"]});
        assert_eq!(checked("remove_ranges", args.clone()), Ok(args));
        assert_eq!(checked("get_project", json!({})), Ok(json!({})));
    }

    #[test]
    fn small_slips_are_put_right() {
        let args = json!({"request": "a", "revision": "3", "text": 2026, "at": "1.5", "look": null, "position": "Top"});
        let right = json!({"request": "a", "revision": 3, "text": "2026", "at": 1.5, "position": "top"});
        assert_eq!(checked("add_title", args), Ok(right));
        let args = json!({"request": "a", "format": "original", "fill": "true"});
        assert_eq!(checked("set_format", args), Ok(json!({"request": "a", "format": "Original", "fill": true})));
        assert_eq!(checked("get_project", json!({"page": 2.0})).unwrap().to_string(), r#"{"page":2}"#);
    }

    #[test]
    fn bad_arguments_say_what_is_wrong() {
        let wrong = |tool, args, message: &str| assert_eq!(checked(tool, args), Err(message.into()));
        wrong("cut_pauses", json!({}), "`request` is missing");
        wrong("cut_pauses", json!({"request": "  "}), "`request` must be text of 1 to 80 characters");
        wrong("cut_pauses", json!({"request": "é".repeat(81)}), "`request` must be text of 1 to 80 characters");
        wrong("cut_pauses", json!({"request": "a", "shortest": 0.1}), "`shortest` must be a number from 0.3 to 5");
        wrong("cut_pauses", json!({"request": "a", "keep": "NaN"}), "`keep` must be a number from 0 to 1");
        wrong("cut_pauses", json!({"request": "a", "preview": 1}), "`preview` must be true or false");
        wrong("cancel_job", json!({"job": "a", "path": "/x"}), "There is no `path`. There is: job");
        wrong("check_job", json!({"job": {}}), "`job` must be text");
        wrong("get_project", json!({"page": 1.5}), "`page` must be a whole number from 1 to 100000");
        wrong("style_captions", json!({"request": "a", "color": "yellow"}), "`color` must be a color like #FFD60A");
        wrong("style_captions", json!({"request": "a", "color": "#ééé"}), "`color` must be a color like #FFD60A");
        wrong("style_captions", json!({"request": "a", "ids": [-1]}), "`ids[0]` must be a whole number");
        wrong("style_captions", json!({"request": "a", "ids": [1e300]}), "`ids[0]` must be a whole number");
        let ranges = |ranges: Value| json!({"request": "a", "revision": 1, "ranges": ranges});
        wrong("remove_ranges", ranges(json!([])), "`ranges` must be a list of 1 to 200 items");
        wrong("remove_ranges", ranges(json!([{"from": 1}])), "`ranges[0].to` is missing");
        wrong("remove_ranges", ranges(json!([{"from": 1, "to": 1e9}])), "`ranges[0].to` must be a number from 0 to 360000");
        let many = vec![json!({"from": 1, "to": 2}); 201];
        wrong("remove_ranges", ranges(many.into()), "`ranges` must be a list of 1 to 200 items");
        let format = json!({"request": "a", "format": "2:1", "fill": true});
        wrong("set_format", format, "`format` must be one of: Original, 16:9, 9:16, 1:1, 4:5, 4:3");
    }
}
