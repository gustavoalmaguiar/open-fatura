// SPDX-License-Identifier: AGPL-3.0-or-later
// Where everything goes. The words come from `sheet`, and are only ever text.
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
#let it = json(bytes(sys.inputs.sheet))
#let line-color = luma(190)
#let quiet = luma(90)

#set document(
  title: it.title + " " + it.number,
  date: datetime(year: it.year, month: it.month, day: it.day, hour: 0, minute: 0, second: 0),
)
#set text(font: "Noto Sans", size: 8.5pt, lang: "pt", region: "PT", hyphenate: false, ligatures: false)
#set par(leading: 0.55em, spacing: 0.7em)
#set smartquote(enabled: false)

// The sum up to the end of a page (Despacho n.º 8632/2014, 2.2.11).
#let carried(page) = {
  let before = query(<carried>).filter(it => it.location().page() <= page)
  if before.len() == 0 { it.nothing_carried } else { before.last().value }
}

#let heading-of-page = grid(
  columns: (1fr, 1fr), column-gutter: 8mm, align: (left, right),
  stack(spacing: 0.55em, strong(lines(it.issuer.slice(0, 1))), lines(it.issuer.slice(1))),
  stack(
    spacing: 0.55em,
    text(13pt, strong(lines((it.title + " " + it.number,)))),
    [Data: #it.date],
    strong(lines(it.notices)),
  ),
)

// Its height depends on the names, so the margin has to follow it.
#context {
  let height = measure(heading-of-page, width: 180mm).height
  set page(
    paper: "a4",
    margin: (x: 15mm, top: 15mm + height + 11mm, bottom: 27mm),
    header-ascent: 0mm,
    footer-descent: 0mm,
    background: rotate(-35deg, reflow: false, text(84pt, fill: luma(228), strong(it.watermark))),
    header: {
      heading-of-page
      block(height: 11mm, width: 100%, align(right + horizon, context if here().page() > 1 [
        Transportado #strong(carried(here().page() - 1))
      ]))
    },
    footer: context {
      let (page, last) = (here().page(), counter(page).final().first())
      block(height: 9mm, width: 100%, align(right + horizon, if page < last [
        A transportar #strong(carried(page))
      ]))
      grid(
        columns: (auto, 1fr, auto), column-gutter: 6mm, align: (left, left, right),
        it.signature,
        // On the page of the QR code it goes right above it (Portaria n.º 195/2020, article 4(3)).
        if page < last { it.atcud },
        [Página #page de #last],
      )
      v(1fr)
    },
  )

  grid(
    columns: (1fr, 1fr), column-gutter: 8mm,
    stack(
      spacing: 0.55em,
      text(fill: quiet)[Cliente],
      strong(lines(it.customer.slice(0, 1))),
      lines(it.customer.slice(1)),
    ),
    stack(
      spacing: 1em,
      ..for (name, value) in it.details {
        (stack(spacing: 0.55em, text(fill: quiet, name), lines((value,))),)
      },
    ),
  )
  v(2mm)
  table(
    columns: (1fr,) + (auto,) * (it.columns.len() - 1),
    align: (left,) + (right,) * (it.columns.len() - 1),
    inset: (x: 4pt, y: 4.5pt),
    stroke: (_, y) => (bottom: if y == 0 { 0.8pt } else { 0.4pt + line-color }),
    table.header(..it.columns.map(it => strong(it))),
    ..for row in it.rows {
      (lines(row.cells.slice(0, 1)),)
      row.cells.slice(1, -1).map(it => [#it])
      ([#row.cells.last()#metadata(row.carried)<carried>],)
    },
  )
  // All of this is only on the last page (2.2.11).
  block(breakable: false, width: 100%, above: 5mm, grid(
    columns: (auto, 1fr, auto), column-gutter: 8mm,
    {
      it.atcud
      block(above: 2.5mm, below: 2.5mm, inset: (left: 0mm), image(
        bytes(it.qr_image), format: "svg", width: float(it.qr_side) * 1mm, alt: "Código QR do documento",
      ))
    },
    {
      if it.taxes.len() > 0 {
        table(
          columns: it.taxes.first().len(), align: (left,) + (right,) * (it.taxes.first().len() - 1),
          inset: (x: 4pt, y: 3pt), stroke: (x: none, y: 0.4pt + line-color),
          table.header(..it.taxes.first().map(it => strong(it))),
          ..it.taxes.slice(1).flatten().map(it => [#it]),
        )
      }
      lines(it.reasons)
    },
    grid(
      columns: 2, column-gutter: 6mm, row-gutter: 2.5mm, align: (left, right),
      ..for (place, (name, value)) in it.totals.enumerate() {
        if place + 1 == it.totals.len() { (text(12pt, strong(name)), text(12pt, strong(value))) }
        else { (name, value) }
      },
    ),
  ))
}
