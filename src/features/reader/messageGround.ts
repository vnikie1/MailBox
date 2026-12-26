/**
 * The colour a message paints behind the whole of itself, or null if it does not.
 *
 * Mail is shown on white paper, in dark mode with a margin of it. A newsletter that brings a
 * ground of its own — nearly always a table or a `<div>` round everything, because `<body>` is
 * something many clients throw away — was then a dark page in a white frame. Knowing its colour,
 * the margin can be the same one.
 *
 * ## When it answers
 *
 * Only when one element holds everything there is to see: as wide as the message, with no text
 * and no picture beside it, all the way down to the element that has the colour. Anything outside
 * that element is written to be read on white, and colouring the paper under it could hide it — a
 * grey line of small print below a dark newsletter, say. White is a wrong frame; invisible text is
 * a wrong message.
 */

/** How deep to look. Mail nests tables, but the ground is near the top or it is not a ground. */
const DEPTH = 12

/** The message keeps a couple of pixels clear on each side, and rounding takes a little more. */
const SLACK = 8

/** Opaque, and something other than the paper's own white. */
function painted(view: Window, element: Element): string | null {
  const colour = view.getComputedStyle(element).backgroundColor
  const parts = colour.match(/[\d.]+/g)?.map(Number) ?? []
  const [red, green, blue, alpha = 1] = parts
  if (red === undefined || alpha < 1) return null
  return red === 255 && green === 255 && blue === 255 ? null : colour
}

function shows(element: Element): boolean {
  return (
    element.textContent.trim() !== '' ||
    element.matches('img') ||
    element.querySelector('img') !== null
  )
}

/** Text of the element's own, outside any of its children. */
function hasLooseText(element: Element): boolean {
  return Array.from(element.childNodes).some(
    (node) => node.nodeType === Node.TEXT_NODE && (node.textContent ?? '').trim() !== '',
  )
}

export function messageGround(doc: Document): string | null {
  const view = doc.defaultView
  if (view === null) return null

  // The page itself, where the sender's stylesheet has coloured it: no margin is outside that.
  const page = painted(view, doc.body) ?? painted(view, doc.documentElement)
  if (page !== null) return page

  const width = doc.documentElement.clientWidth - SLACK
  let current: Element = doc.body

  for (let depth = 0; depth < DEPTH; depth += 1) {
    if (hasLooseText(current)) return null

    const visible = Array.from(current.children).filter(shows)
    const only = visible[0]
    if (visible.length !== 1 || only === undefined) return null
    if (only.getBoundingClientRect().width < width) return null

    const colour = painted(view, only)
    if (colour !== null) return colour
    current = only
  }

  return null
}
