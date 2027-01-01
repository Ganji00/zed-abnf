# ABNF for Zed

[ABNF](https://www.rfc-editor.org/rfc/rfc5234) support for [Zed](https://zed.dev), for reading and writing the
grammars in RFCs and protocol specs. Covers RFC 5234, the case-sensitive strings of RFC 7405, and the `#` list operator
of RFC 9110.

- **Highlighting, outline, bracket matching, indentation, and Vim text objects.**
- **Go to definition, find references, and rename.** Rule names ignore case, and `=/` counts as a definition.
- **Hover.** A rule shows its definition and the comment above it, `%x41-5A` shows `A` to `Z`, and a core rule such as
  `LWSP` shows its text from the RFC.
- **Diagnostics.** Undefined and duplicate rules, empty ranges, unbalanced brackets, and other syntax errors.
- **Completion.** Rules and core rules. At the start of a line: the rules you use but have not defined yet.

Files that use LF, UTF-8 comments, or a rule list indented as a whole (as copied out of an RFC) work as they are.

## Settings

The language server is downloaded on first use. To use your own build, put `abnf-language-server` on your `PATH` or set
its path:

```json
{
  "lsp": {
    "abnf-language-server": {
      "binary": { "path": "/path/to/abnf-language-server" },
      "initialization_options": {
        // For a grammar split across files: do not report rules that this file does not define.
        "undefinedRules": false
      }
    }
  }
}
```

## Development

| Path                    | What it is                                         |
| ----------------------- | -------------------------------------------------- |
| `languages/`, `src/`    | The extension: queries, and the server download    |
| `tree-sitter-abnf/`     | The grammar. Run `tree-sitter generate` after edits |
| `abnf-language-server/` | The language server                                |

`script/dev-extension` builds a copy that Zed can install with `zed: install dev extension`, with the grammar and server
from your working tree.

To release, set the same version in `extension.toml`, `Cargo.toml` and `abnf-language-server/Cargo.toml`, set the
grammar's `rev` in `extension.toml` to a pushed commit, and push a `v<version>` tag. Once the release has its binaries,
update the extension in [zed-industries/extensions](https://github.com/zed-industries/extensions).

## License

[MIT](LICENSE)
