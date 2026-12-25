use super::*;
use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern, PatternElement};

type Variables = BTreeSet<String>;
type Schema = BTreeMap<String, Variables>;

fn inline(expr: &InlineExpression<&str>, names: &mut Variables) {
    match expr {
        InlineExpression::VariableReference { id } => {
            names.insert(id.name.into());
        }
        InlineExpression::Placeable { expression: expr } => expression(expr, names),
        InlineExpression::FunctionReference { arguments, .. }
        | InlineExpression::TermReference {
            arguments: Some(arguments),
            ..
        } => {
            for arg in &arguments.positional {
                inline(arg, names);
            }
            for arg in &arguments.named {
                inline(&arg.value, names);
            }
        }
        _ => (),
    }
}

fn expression(expr: &Expression<&str>, names: &mut Variables) {
    match expr {
        Expression::Inline(value) => inline(value, names),
        Expression::Select { selector, variants } => {
            inline(selector, names);
            for variant in variants {
                pattern(&variant.value, names);
            }
        }
    }
}

fn pattern(value: &Pattern<&str>, names: &mut Variables) {
    for element in &value.elements {
        if let PatternElement::Placeable { expression: expr } = element {
            expression(expr, names);
        }
    }
}

fn schema(data: String) -> Result<Schema, String> {
    let source = FluentResource::try_new(data).map_err(|(_, errors)| format!("{errors:?}"))?;
    let mut keys = Schema::new();
    for entry in source.entries() {
        if let Entry::Message(message) = entry {
            let key = message.id.name;
            let mut names = Variables::new();
            pattern(
                message
                    .value
                    .as_ref()
                    .ok_or_else(|| format!("{key}: missing value"))?,
                &mut names,
            );
            if keys.insert(key.into(), names).is_some() {
                return Err(format!("duplicate: {key}"));
            }
        }
    }
    Ok(keys)
}

fn validate(path: &Path, reference: &Schema, seen: &mut BTreeSet<String>) -> Result<(), String> {
    let (id, data) = read(path)?;
    if !seen.insert(id.clone()) {
        return Err(format!("duplicate language: {id}"));
    }
    let actual = schema(data.clone())?;
    let catalog = bundle(&id, data)?;
    let mut missing = Vec::new();
    let mut failures = Vec::new();
    let mut count = 0;
    for (key, expected) in reference {
        let Some(names) = actual.get(key) else {
            missing.push(key.as_str());
            if key == "language-name" || matches!(id.as_str(), "en" | "ru") {
                failures.push(format!("missing: {key}"));
            }
            continue;
        };
        if names != expected {
            failures.push(format!("{key}: expected {expected:?}, found {names:?}"));
            continue;
        }
        let mut args = FluentArgs::new();
        for name in names {
            args.set(name.as_str(), 1);
        }
        if render(&catalog, key, Some(&args)).is_none() {
            failures.push(format!("{key}: formatting failed"));
        } else if key != "language-name" {
            count += 1;
        }
    }
    let extra = actual
        .keys()
        .filter(|k| !reference.contains_key(*k))
        .collect::<Vec<_>>();
    let total = reference.len() - 1;
    println!(
        "{}: {count}/{total} ({:.1}%) missing: {missing:?} extra: {extra:?}",
        path.display(),
        100.0 * count as f64 / total as f64
    );
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join(", "))
    }
}

pub(crate) fn check(path: &Path) -> Result<(), String> {
    let reference = schema(ENGLISH.to_string()).map_err(|error| format!("en.ftl: {error}"))?;
    for msg in Msg::ALL {
        if !reference.contains_key(msg.key()) {
            return Err(format!("en.ftl: missing {}", msg.key()));
        }
    }
    let paths = if path.is_dir() {
        files(path).map_err(|e| e.to_string())?
    } else {
        vec![path.to_owned()]
    };
    let mut errors = Vec::new();
    let mut seen = BTreeSet::new();
    for file in paths {
        if let Err(e) = validate(&file, &reference, &mut seen) {
            errors.push(format!("{}: {e}", file.display()));
        }
    }
    if path.is_dir() {
        for lang in ["en", "ru"] {
            if !seen.contains(lang) {
                errors.push(format!("missing {lang}.ftl"));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn community_catalogs_can_omit_messages_but_must_preserve_variables() {
        let dir = gtk::glib::mkdtemp(std::env::temp_dir().join("ddterm-check-XXXXXX")).unwrap();
        let path = dir.join("de.ftl");
        fs::write(
            &path,
            "language-name = Deutsch\nterminal-title = Terminal { $number }",
        )
        .unwrap();
        check(&path).unwrap();
        for (data, reason) in [
            ("settings = Test", "language-name"),
            ("language-name = A\nlanguage-name = B", "duplicate"),
            ("language-name = A\nsettings = {", "ParserError"),
            (
                "language-name = A\nterminal-title = { $number ->\n [one] Eins\n *[other] { $wrong }\n}",
                "wrong",
            ),
        ] {
            fs::write(&path, data).unwrap();
            let error = check(&path).unwrap_err();
            assert!(
                error.contains("de.ftl") && error.contains(reason),
                "{error}"
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
