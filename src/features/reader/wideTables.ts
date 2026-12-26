/**
 * Gives a table of figures the width it needs, in a box of its own that scrolls.
 *
 * The frame lets any word break anywhere, which is what keeps one long URL from forcing a whole
 * message sideways. In a table it does harm: a cell that may break anywhere has a least width of
 * one letter, so fourteen columns were always "able" to fit, and a figure came out as `1096.0`
 * over `0`. They were meant to scroll instead — docs/03 §6.7 — and never did, because the class
 * that said so went on the `<table>`, and `overflow` does nothing on a table box.
 *
 * ## Which tables
 *
 * Only tables of data. Mail is laid out in tables too, and a layout that may no longer break a
 * long link would grow past the window — so a table with another table or a picture inside it is
 * left alone, and so is one with only a few columns, which has room to spare.
 */

/** Fewer columns than this always have room for a word each. */
const DATA_COLUMNS = 5

function isData(table: HTMLTableElement): boolean {
  if (table.querySelector('table, img') !== null) return false

  // The first few rows settle it, and a message can have a hundred thousand.
  const rows = table.querySelectorAll<HTMLTableRowElement>('tr:nth-child(-n + 3)')
  return Array.from(rows).some((row) => row.cells.length >= DATA_COLUMNS)
}

export function fitWideTables(doc: Document): void {
  for (const table of doc.querySelectorAll('table')) {
    if (!isData(table)) continue

    // Whole words first, and then see whether it still fits. Asked in the other order it always
    // did, which is the fault described above.
    table.classList.add('halcyon-data')
    const room = table.parentElement?.clientWidth ?? doc.documentElement.clientWidth
    if (table.scrollWidth <= room) continue

    const box = doc.createElement('div')
    box.className = 'halcyon-scroll'
    table.replaceWith(box)
    box.append(table)
  }
}
