// SPDX-License-Identifier: AGPL-3.0-or-later
// Where everything goes. The words come from `sheet`, and are only ever text.
#let it = json(bytes(sys.inputs.sheet))

// Black on white, because many print it that way. Secondary text still has a contrast of 6 to 1.
#let base = 9pt
#let ink = luma(20)
#let quiet = luma(95)
#let hairline = 0.5pt + luma(200)
#let rule = 0.8pt + ink
#let margin = 20mm
// The customer and the totals share this column.
#let side = 72mm

#set document(
  title: it.title + " " + it.number,
  date: datetime(year: it.year, month: it.month, day: it.day, hour: 0, minute: 0, second: 0),
)
#set text(font: "Inter", size: base, fill: ink, lang: "pt", region: "PT", hyphenate: false, ligatures: false)
#set par(leading: 0.6em, spacing: 0.8em)
#set smartquote(enabled: false)
// So that numbers line up in columns. Elsewhere it would push the dashes of a date apart.
#show table: set text(number-width: "tabular")

// A word that is wider than its column has no place to break, and would go over the next one. It's cut
// where the line ends, so that a word that fits stays whole when someone copies the text.
#let fit(value, width) = {
  let (parts, end) = ((), 0)
  for word in value.matches(regex("\\S{10,}")) {
    if measure(word.text).width <= width { continue }
    parts.push(value.slice(end, word.start))
    let line = ""
    for letter in word.text.clusters() {
      if measure(line + letter).width > width {
        parts += (line, linebreak())
        line = ""
      }
      line += letter
    }
    parts.push(line)
    end = word.end
  }
  parts.push(value.slice(end))
  parts.map(it => [#it]).join()
}
#let lines(texts) = layout(it => texts.map(text => fit(text, it.width)).join(linebreak()))
#let small(body) = text(size: base - 1.25pt, fill: quiet, body)
#let strong(body) = text(weight: "semibold", body)
#let fact(name, value) = stack(spacing: 0.55em, small(name), value)

// The sum up to the end of a page (Despacho n.º 8632/2014, 2.2.11).
#let carried(page) = {
  let before = query(<carried>).filter(it => it.location().page() <= page)
  if before.len() == 0 { it.nothing_carried } else { before.last().value }
}
#let transport(name, page) = [#small(name) #h(2mm) #strong(carried(page))]

// The number isn't on the first line, which a printer may cut (2.2.12).
#let heading-of-page = grid(
  columns: (1fr, 1fr), column-gutter: 8mm, align: (left + top, right + top),
  stack(
    spacing: 0.75em,
    text(size: base + 1.5pt, strong(lines(it.issuer.slice(0, 1)))),
    small(lines(it.issuer.slice(1))),
  ),
  stack(
    spacing: 0.8em,
    text(weight: "medium", lines(it.notices)),
    text(size: 17pt, tracking: -0.01em, strong(lines((it.title + " " + it.number,)))),
  ),
)

#let customer = stack(
  spacing: 0.55em,
  small[Cliente],
  text(size: base + 1pt, strong(lines(it.customer.slice(0, 1)))),
  lines(it.customer.slice(1)),
)

#let facts = {
  let all = (("Data", it.date),) + it.details
  // Dates are short, and go side by side.
  let is-short = ((_, value)) => value.len() <= 10
  stack(
    spacing: 4mm,
    stack(dir: ltr, spacing: 10mm, ..all.filter(is-short).map(((name, value)) => fact(name, value))),
    ..all.filter(it => not is-short(it)).map(((name, value)) => fact(name, lines((value,)))),
  )
}

#let rows = {
  let last = it.columns.len() - 1
  table(
    columns: (1fr,) + (auto,) * last,
    align: (left,) + (right,) * last,
    inset: (x, y) => (
      left: if x == 0 { 0pt } else { 7pt },
      right: if x == last { 0pt } else { 7pt },
      y: if y == 0 { 4.5pt } else { 6.5pt },
    ),
    stroke: (_, y) => (bottom: if y == 0 { rule } else { hairline }),
    table.header(..it.columns.map(it => text(weight: "medium", small(it)))),
    ..for row in it.rows {
      (text(weight: "medium", lines(row.cells.slice(0, 1))),)
      row.cells.slice(1, -1).map(it => [#it])
      ([#row.cells.last()#metadata(row.carried)<carried>],)
    },
  )
}

#let taxes = {
  let count = it.taxes.first().len()
  grid(
    columns: (1fr,) + (auto,) * (count - 1),
    column-gutter: 5mm, row-gutter: 2.2mm,
    align: (left,) + (right,) * (count - 1),
    ..it.taxes.first().map(small),
    ..it.taxes.slice(1).flatten().map(it => [#it]),
  )
  v(2.5mm)
  line(length: 100%, stroke: hairline)
  v(2.5mm)
}

#let totals = {
  let (name, value) = it.totals.last()
  grid(
    columns: (1fr, auto), row-gutter: 2.6mm, align: (left, right),
    ..it.totals.slice(0, -1).flatten().map(it => [#it]),
  )
  v(2.8mm)
  line(length: 100%, stroke: rule)
  v(2.8mm)
  grid(
    columns: (1fr, auto), align: (left + horizon, right + horizon),
    text(size: base + 2pt, strong(name)), text(size: 16pt, tracking: -0.01em, strong(value)),
  )
}

// Its height depends on the names, so the margin has to follow it.
#context {
  let height = measure(heading-of-page, width: 210mm - 2 * margin).height
  set page(
    paper: "a4",
    margin: (x: margin, top: 15mm + height + 9mm, bottom: 24mm),
    header-ascent: 0mm,
    footer-descent: 0mm,
    background: place(center + horizon, dy: 22mm, rotate(
      -35deg,
      reflow: false,
      text(size: 74pt, fill: luma(232), tracking: 0.04em, strong(it.watermark)),
    )),
    header: {
      heading-of-page
      block(height: 9mm, width: 100%, spacing: 0pt, align(right + bottom, pad(
        bottom: 2mm,
        context if here().page() > 1 { transport("Transportado", here().page() - 1) },
      )))
    },
    footer: context {
      let (page, last) = (here().page(), counter(page).final().first())
      block(height: 9mm, width: 100%, spacing: 0pt, align(
        right + horizon,
        if page < last { transport("A transportar", page) },
      ))
      line(length: 100%, stroke: hairline)
      v(1.5mm)
      small(grid(
        columns: (1fr, auto),
        // On the page of the QR code it goes right above it (Portaria n.º 195/2020, article 4(3)).
        if page < last { it.atcud },
        [Página #page de #last],
      ))
      v(1fr)
    },
  )

  // The window of an envelope is on the right, and so is the customer.
  v(6mm)
  grid(columns: (1fr, side), column-gutter: 10mm, facts, customer)
  v(9mm)
  rows
  // All of this is only on the last page (2.2.11).
  block(breakable: false, width: 100%, above: 8mm, grid(
    columns: (auto, 1fr, side), column-gutter: 9mm,
    {
      small(it.atcud)
      // The white around it keeps the watermark away.
      block(above: 2.6mm, below: 2.6mm, fill: white, outset: 2.5mm, image(
        bytes(it.qr_image), format: "svg", width: float(it.qr_side) * 1mm, alt: "Código QR do documento",
      ))
      small(it.signature)
    },
    small(lines(it.reasons)),
    {
      set text(number-width: "tabular")
      if it.taxes.len() > 0 { taxes }
      totals
    },
  ))
}
