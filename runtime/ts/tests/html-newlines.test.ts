import { expect, test } from "bun:test"
import {
  fragment,
  type Html,
  p,
  pre,
  renderForDom,
  renderToString,
  span,
  text,
  textarea,
} from "../src/html"

// What the page and the DOM adapter write must be read back as written.
const cases: readonly [Html<never>, string][] = [
  [textarea({ value: "\na" }), "\n\na</textarea>"],
  [textarea({ value: "a\n" }), "a\n</textarea>"],
  [pre({ children: "\n\na" }), "<pre>\n\n\na</pre>"],
  [pre({ children: [text(""), fragment([text("\na")])] }), "<pre>\n\na</pre>"],
  [
    pre({ children: [span({ children: "\na" })] }),
    "<pre><span>\na</span></pre>",
  ],
  [pre({ children: "" }), "<pre></pre>"],
  [pre({ children: "\r\na" }), "<pre>&#13;\na</pre>"],
  [
    p({ title: "x\r\ny", children: "\na\r\nb" }),
    '<p title="x&#13;\ny">\na&#13;\nb</p>',
  ],
]

test("newlines survive an HTML parser", () => {
  for (const [value, expected] of cases) {
    expect(renderToString(value)).toEndWith(expected)
    expect(renderForDom(value).html).toEndWith(expected)
  }
})
