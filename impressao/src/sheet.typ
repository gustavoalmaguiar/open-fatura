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
#set text(font: "Inter", size: base, fill: ink, lang: "pt", region: "PT", hyphenate: false, ligatures: false, features: (calt: 0))
// Without `calt`, or Inter would draw `->` as an arrow and `3x4` as a multiplication.
#set par(leading: 0.6em, spacing: 0.8em)
#set smartquote(enabled: false)
// So that numbers line up in columns. Elsewhere it would push the dashes of a date apart.
#show table: set text(number-width: "tabular")

// A word that is wider than its column has no place to break, and would go over the next one. It's cut
// where the line ends, so that a word that fits stays whole when someone copies the text.
//
// One with a hyphen that fits is never divided there. In Portuguese the hyphen would be written again in
// the next line, and `NC 2026-LOJA/1` would have two.
#let fit(value, width) = {
  let (parts, end) = ((), 0)
  for word in value.matches(regex("[^ \\n]{10,}|[^ \\n]*-[^ \\n]*")) {
    let has-hyphen = word.text.contains("-")
    let fits = measure(word.text).width <= width
    if fits and not has-hyphen { continue }
    parts.push(value.slice(end, word.start))
    end = word.end
    if fits {
      parts.push(box(word.text))
      continue
    }
    // Letters have about the same width, so the first guess is almost right. Measuring each one would
    // take seconds in a long document.
    let letters = word.text.clusters()
    let average = measure(word.text).width / letters.len()
    let is-fitting(from, to) = measure(letters.slice(from, to).join()).width <= width
    let start = 0
    while start < letters.len() {
      let stop = calc.min(letters.len(), start + calc.max(1, calc.floor(width / average)))
      while stop > start + 1 and not is-fitting(start, stop) { stop -= 1 }
      while stop < letters.len() and is-fitting(start, stop + 1) { stop += 1 }
      let part = letters.slice(start, stop).join()
      parts.push(if has-hyphen { box(part) } else { part })
      if stop < letters.len() { parts.push(linebreak()) }
      start = stop
    }
  }
  parts.push(value.slice(end))
  parts.map(it => [#it]).join()
}
#let lines(texts) = layout(it => texts.map(text => fit(text, it.width)).join(linebreak()))
#let small(body) = text(size: base - 1.25pt, fill: quiet, body)
#let strong(body) = text(weight: "semibold", body)
#let fact(name, value) = stack(spacing: 0.55em, small(name), value)

// The sum up to here (Despacho n.º 8632/2014, 2.2.11). In a header it's the one of the pages before,
// and in a footer it already has the lines of this page.
#let carried = state("carried", it.nothing_carried)
#let transport(name) = [#small(name) #h(2mm) #strong(carried.get())]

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
  // Dates are short, and go two by two.
  let is-short = ((_, value)) => value.len() <= 10
  stack(
    spacing: 4mm,
    grid(
      columns: 2, column-gutter: 10mm, row-gutter: 4mm,
      ..all.filter(is-short).map(((name, value)) => fact(name, value)),
    ),
    ..all.filter(it => not is-short(it)).map(((name, value)) => fact(name, lines((value,)))),
  )
}

// How much room the columns after the description need, from the longest text of each one.
#let others = {
  let longest(column) = {
    let texts = it.rows.map(row => row.cells.at(column))
    texts.fold(it.columns.at(column), (a, b) => if b.len() > a.len() { b } else { a })
  }
  range(1, it.columns.len()).map(longest)
}

#let rows-under-descriptions() = {
  let count = it.columns.len() - 1
  let of-page = 210mm - 2 * margin
  let gap = 5pt
  // The quantity is what gives way, because its unit is made of words. With very large amounts the
  // letters are smaller.
  let sizes = (base, base - 1pt, base - 2pt)
  let is-enough(size) = {
    let widths = others.slice(1).map(it => measure(text(size: size, number-width: "tabular", it)).width)
    of-page - widths.sum(default: 0pt) - 2 * gap * (count - 1) >= 30mm
  }
  let size = sizes.find(is-enough)
  if size == none { size = sizes.last() }
  set text(size: size)
  table(
    columns: (1fr,) + (auto,) * (count - 1),
    align: (x, _) => bottom + if x == 0 { left } else { right },
    inset: (x, y) => (
      left: if x == 0 { 0pt } else { gap },
      right: if x == count - 1 { 0pt } else { gap },
      y: if y == 0 { 4.5pt } else { 6.5pt },
    ),
    stroke: (_, y) => (bottom: if y == 0 { rule } else { hairline }),
    table.header(..it.columns.enumerate().slice(1).map(((place, name)) => text(
      weight: "medium",
      small(if place == 1 { it.columns.first() + " / " + name } else { name }),
    ))),
    ..for row in it.rows {
      // The description goes over the whole line, but in the first cell, so that a page never ends
      // between it and its amounts.
      // Measured with the same digits that the table has, which are wider.
      let description = block(width: of-page, text(
        size: base,
        number-width: "tabular",
        weight: "medium",
        lines(row.cells.slice(0, 1)),
      ))
      let first = stack(
        spacing: 0.7em,
        box(width: 0pt, height: measure(description).height, place(description)),
        lines(row.cells.slice(1, 2)),
      )
      (table.cell(breakable: false, first),)
      row.cells.slice(2, -1).map(it => [#it])
      ([#row.cells.last()#carried.update(row.carried)],)
    },
  )
}

#let rows-beside-descriptions() = {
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
      // Whole, so that a page never ends in the middle of it.
      let description = text(weight: "medium", lines(row.cells.slice(0, 1)))
      (table.cell(breakable: false, description),)
      row.cells.slice(1, -1).map(it => [#it])
      ([#row.cells.last()#carried.update(row.carried)],)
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
  let needed = others.map(it => measure(text(number-width: "tabular", it)).width + 14pt).sum()
  let is-narrow = 210mm - 2 * margin - needed < 50mm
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
      // What repeats isn't read out loud, so the first page has it in the text.
      block(height: height, spacing: 0pt, context if here().page() > 1 { heading-of-page })
      block(height: 9mm, width: 100%, spacing: 0pt, align(right + bottom, pad(
        bottom: 2mm,
        context if here().page() > 1 { transport("Transportado") },
      )))
    },
    footer: context {
      let (page, last) = (here().page(), counter(page).final().first())
      block(height: 9mm, width: 100%, spacing: 0pt, align(
        right + horizon,
        if page < last { transport("A transportar") },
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

  place(top, dy: -height - 9mm, heading-of-page)
  // The window of an envelope is on the right, and so is the customer.
  v(6mm)
  grid(columns: (1fr, side), column-gutter: 10mm, facts, customer)
  v(9mm)
  if is-narrow { rows-under-descriptions() } else { rows-beside-descriptions() }
  // All of this is only on the last page (2.2.11).
  block(breakable: false, width: 100%, above: 8mm, grid(
    columns: (auto, 1fr, side), column-gutter: 9mm,
    {
      // Long codes are divided. The totals and the reasons need the rest of the line.
      block(width: calc.min(measure(small(it.atcud)).width + 1pt, 50mm), small(lines((it.atcud,))))
      // The white around it keeps the watermark away. The code above has more room than that, or the
      // white would hide the part of a `j` that goes under the line.
      block(above: 3.4mm, below: 2.6mm, fill: white, outset: 2.5mm, image(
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
