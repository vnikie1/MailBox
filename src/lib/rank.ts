/**
 * Ranks a name against what has been typed. Higher is better, `null` means no match.
 *
 * The ordering matters more than it looks: a prefix match ranks above a contained match, so
 * typing "arch" puts Archive first rather than "Research Notes" — otherwise the top result
 * changes under the user between keystrokes, and Enter acts on something they did not look at.
 *
 * Shared by the mailbox picker and the command palette, which would otherwise answer the same
 * letters in two different orders.
 */
export function rankName(name: string, query: string): number | null {
  const haystack = name.toLowerCase()
  const needle = query.toLowerCase()

  if (needle === '') return 0
  if (haystack === needle) return 4
  if (haystack.startsWith(needle)) return 3

  // A word inside the name — "Bank" in "HDFC Bank" — ranks above a match in the middle of a
  // word, which is usually a coincidence.
  if (haystack.split(/[\s/\\-]+/).some((word) => word.startsWith(needle))) return 2
  if (haystack.includes(needle)) return 1

  return null
}
