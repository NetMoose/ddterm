# Translating ddterm

Use a ddterm build that includes `--check-translations`. Keep its `lib/` and
`locales/` directories beside the executable. No Rust toolchain is needed.
The examples use a German translation and assume you unpacked ddterm into
`~/.local/opt/ddterm`.

## Start a translation

Fork NetMoose/ddterm on GitHub, clone your fork and run these commands
from the repository root. For an existing translation, edit its file directly
and skip the copy.

```sh
git switch -c translate-de
cp locales/en.ftl locales/de.ftl
```

Use a BCP 47 language tag such as `de` or `pt-BR` for the file name. Save it as
UTF-8. Set `language-name` to the language's own name without variables.
Keep the message identifiers. Remove messages you have yet to translate so
ddterm can fall back to the base language and then English. A small first
contribution can contain just these lines.

```ftl
language-name = Deutsch
settings = Einstellungen
terminal-title = Terminal { $number }
close-prompt = „{ $title }“ schließen?
```

Use plain text and keep the original variables, including their spelling.
Only `$number` is numeric. You can move variables to suit the sentence.
Fluent supports plural forms. For example, a Polish translation could use
the following pattern if it needs to distinguish tab number one.

```ftl
terminal-title = { $number ->
    [one] Pierwszy terminal
   *[other] Terminal { $number }
    }
```

The star selects the default branch. The number is a stable tab identifier,
so a simple `Terminal { $number }` usually suffices.

## Check and preview

```sh
app="$HOME/.local/opt/ddterm/ddterm"
"$app" --check-translations locales/de.ftl
dir="${XDG_CONFIG_HOME:-$HOME/.config}/ddterm/locales"
mkdir -p "$dir"
cp -i locales/de.ftl "$dir/de.ftl"
```

Open **Settings → Reload translations**, then select **Deutsch**.
Edit the repository file, copy it again and reload to see the changes.
Profile messages override the bundled messages for the same tag. Move the
preview file out of that directory and reload when you finish testing.
Check long labels, search, tabs and dialogs. GTK's own buttons can follow
the desktop language.

## Submit a pull request

```sh
"$app" --check-translations locales
git add locales/de.ftl
git diff --cached -- locales/de.ftl
git commit -m "Add German interface translation"
git push -u origin translate-de
```

Open a pull request to `NetMoose/ddterm` on `main`. Mention the language and
what you previewed. GitHub Actions checks all catalogs before packaging.
Coverage counts valid translated messages from the English reference,
excluding `language-name`. Missing and extra keys are listed separately.
English and Russian must be complete. Partial community translations are
welcome. Fix syntax errors, duplicate keys, missing language names and
variable mismatches before submitting. Use a build from the same revision
when checking changes to the English reference.
