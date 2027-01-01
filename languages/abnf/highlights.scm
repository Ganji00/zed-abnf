; References, then the more specific definitions: the last match wins.
(rulename) @type

(core_rulename) @type.builtin

(rule
  name: (rulename) @function)

(quoted_string) @string

(string_prefix) @string.special

(number) @number

(prose) @text.literal

(repeat) @keyword

[
  "="
  "=/"
  "/"
] @operator

[
  "("
  ")"
  "["
  "]"
] @punctuation.bracket

(comment) @comment
