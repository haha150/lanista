//! Reads Packer files (`*.pkr.hcl` and `*.pkr.json`), as far as this works without running Packer.

use anyhow::{Context as _, bail};
use hcl::eval::{Context, Evaluate};
use hcl::expr::TemplateExpr;
use hcl::{Expression, Map, Value};
use std::path::Path;

/// The ends of the names of Packer files.
pub const ENDINGS: [&str; 2] = ["pkr.hcl", "pkr.json"];

type Attributes = Vec<(String, Expression)>;

/// The blocks that matter here: a block is its labels and its attributes.
#[derive(Debug, Default)]
pub struct PackerFile {
    pub variables: Vec<(String, Attributes)>,
    locals: Vec<Attributes>,
    sources: Vec<Attributes>,
}

impl PackerFile {
    pub fn read(path: &Path) -> anyhow::Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("open {}", path.display()))?;
        let is_json = path.extension().is_some_and(|e| e == "json");
        Self::parse(&text, is_json).with_context(|| format!("parse {}", path.display()))
    }

    pub fn parse(text: &str, is_json: bool) -> anyhow::Result<Self> {
        let mut file = Self::default();
        if is_json {
            let content: serde_json::Value = serde_json::from_str(text)?;
            for (kind, labels) in [("variable", 1), ("locals", 0), ("source", 2)] {
                file.add_json(kind, labels, &mut Vec::new(), &content[kind])?;
            }
            return Ok(file);
        }
        let body = hcl::parse(text).map_err(|e| match e {
            // Without the text of the file, which could be a link to one that is secret
            hcl::Error::Parse(e) => {
                anyhow::anyhow!("line {}: {}", e.location().line(), e.message())
            }
            e => e.into(),
        })?;
        for block in body.blocks() {
            let labels = block
                .labels()
                .iter()
                .map(|l| l.as_str().to_owned())
                .collect();
            let attributes = block.body().attributes();
            let attributes = attributes.map(|a| (a.key().to_owned(), a.expr().clone()));
            file.add(block.identifier(), labels, attributes.collect())?;
        }
        Ok(file)
    }

    fn add(&mut self, kind: &str, labels: Vec<String>, content: Attributes) -> anyhow::Result<()> {
        match (kind, &labels[..]) {
            ("variable", [name]) => self.variables.push((name.clone(), content)),
            ("locals", []) => self.locals.push(content),
            ("source", [_, _]) => self.sources.push(content),
            ("variable" | "locals" | "source", _) => {
                bail!("a {kind} block has the wrong number of labels")
            }
            _ => {}
        }
        Ok(())
    }

    /// In JSON, labels are the keys of nested objects. Everywhere may be a list of objects instead of one.
    fn add_json(
        &mut self,
        kind: &str,
        depth: usize,
        labels: &mut Vec<String>,
        content: &serde_json::Value,
    ) -> anyhow::Result<()> {
        match content {
            serde_json::Value::Null => Ok(()),
            serde_json::Value::Array(all) => all
                .iter()
                .try_for_each(|c| self.add_json(kind, depth, labels, c)),
            serde_json::Value::Object(fields) if depth == 0 => {
                let attributes = fields.iter().map(|(k, v)| (k.clone(), json_expression(v)));
                self.add(kind, labels.clone(), attributes.collect())
            }
            serde_json::Value::Object(fields) => fields.iter().try_for_each(|(label, content)| {
                labels.push(label.clone());
                let done = self.add_json(kind, depth - 1, labels, content);
                labels.pop();
                done
            }),
            _ => bail!("{kind} must be an object"),
        }
    }

    pub fn declares(&self, variable: &str) -> bool {
        self.variables.iter().any(|(name, _)| name == variable)
    }

    /// The default value of a variable as text; empty when it has none. Packer wants literal values here.
    pub fn default_of(&self, variable: &str) -> String {
        text(self.defaults().swap_remove(variable))
    }

    fn defaults(&self) -> Map<String, Value> {
        let nothing = Context::new();
        let default = |attributes: &Attributes| evaluate(find(attributes, "default")?, &nothing);
        let variables = self.variables.iter();
        variables
            .filter_map(|(name, a)| Some((name.clone(), default(a)?)))
            .collect()
    }

    /// The name of the VM that this makes, which is the name of the template. Empty when it cannot be found out.
    pub fn vm_name(&self) -> String {
        let mut defaults = self.defaults();
        let mut context = Context::new();
        context.declare_var("var", defaults.clone());
        let locals: Map<String, Value> = self
            .locals
            .iter()
            .flatten()
            .filter_map(|(name, value)| Some((name.clone(), evaluate(value, &context)?)))
            .collect();
        context.declare_var("local", locals);
        let in_sources = self.sources.iter().filter_map(|s| find(s, "vm_name"));
        in_sources
            .map(|name| text(evaluate(name, &context)))
            .find(|name| !name.is_empty())
            .unwrap_or_else(|| text(defaults.swap_remove("vm_name")))
    }
}

fn find<'a>(attributes: &'a Attributes, name: &str) -> Option<&'a Expression> {
    attributes.iter().find(|(n, _)| n == name).map(|(_, v)| v)
}

/// `None` for null, and for what only Packer knows, for example the result of a function.
fn evaluate(expression: &Expression, context: &Context) -> Option<Value> {
    expression.evaluate(context).ok().filter(|v| !v.is_null())
}

fn text(value: Option<Value>) -> String {
    match value {
        Some(Value::String(s)) => s.trim().to_owned(),
        _ => String::new(),
    }
}

fn json_expression(value: &serde_json::Value) -> Expression {
    match value {
        serde_json::Value::Null => Expression::Null,
        serde_json::Value::Bool(b) => Expression::Bool(*b),
        serde_json::Value::Number(n) => n.as_i64().map_or_else(
            || {
                n.as_f64()
                    .and_then(hcl::Number::from_f64)
                    .map_or(Expression::Null, Expression::Number)
            },
            Expression::from,
        ),
        serde_json::Value::String(s) if s.contains("${") || s.contains("%{") => {
            Expression::from(TemplateExpr::QuotedString(s.clone()))
        }
        serde_json::Value::String(s) => Expression::String(s.clone()),
        serde_json::Value::Array(all) => {
            Expression::Array(all.iter().map(json_expression).collect())
        }
        serde_json::Value::Object(fields) => {
            let fields = fields
                .iter()
                .map(|(k, v)| (hcl::expr::ObjectKey::from(k.as_str()), json_expression(v)));
            Expression::Object(fields.collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str, is_json: bool) -> String {
        PackerFile::parse(text, is_json).unwrap().vm_name()
    }

    #[test]
    fn names() {
        let variable = "variable \"vm_name\" {\n  type = string\n  default = \" a-template \"\n}\n";
        assert_eq!(name(variable, false), "a-template");
        let source = |value: &str| {
            format!(
                "{variable}source \"proxmox-iso\" \"x\" {{\n  vm_name = {value}\n  a {{}}\n}}\n"
            )
        };
        assert_eq!(name(&source("\"b\""), false), "b");
        assert_eq!(name(&source("var.vm_name"), false), " a-template ".trim());
        assert_eq!(name(&source("\"${var.vm_name}\""), false), "a-template");
        assert_eq!(name(&source("\"x-${var.none}\""), false), "a-template");
        assert_eq!(name(&source("lower(\"B\")"), false), "a-template");
        let local = format!(
            "{}locals {{\n  n = \"c-${{var.vm_name}}\"\n  t = timestamp()\n}}\n",
            source("local.n")
        );
        assert_eq!(name(&local, false), "c- a-template");
        assert_eq!(name("", false), "");
        assert!(PackerFile::parse("variable {", false).is_err());
        assert!(PackerFile::parse("variable \"a\" \"b\" {}", false).is_err());
    }

    #[test]
    fn json_files() {
        let text = r#"{"variable": {"vm_name": {"default": "j"}, "n": [{"default": 1}]},
            "source": {"proxmox-iso": {"x": {"vm_name": "${var.vm_name}-1", "a": [{"b": null}]}}}}"#;
        let file = PackerFile::parse(text, true).unwrap();
        assert_eq!(file.vm_name(), "j-1");
        assert!(file.declares("n") && !file.declares("x"));
        assert!(PackerFile::parse("{\"variable\": 1}", true).is_err());
        assert_eq!(name("{}", true), "");
    }
}
