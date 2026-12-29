import type { SyncDifference } from '@/lib/generated/SyncDifference'

/** A difference in words, for the page that asks which side counts. */
export interface DifferenceInWords {
  key: string
  what: string
  theirs: string
  ours: string
}

/** Long enough to recognise a signature by. */
const EXCERPT = 60

const PREFERENCES: Record<string, string> = {
  theme: 'Theme',
  density: 'Density',
  sortOrder: 'Sort order',
  previewLines: 'Preview lines',
  photos: 'Contact photos',
  remoteImages: 'Remote images',
  undoSeconds: 'Undo Send',
  junkOnlyMarks: 'Junk filter',
}

const CHOICES: Record<string, string> = {
  system: 'Like Windows',
  light: 'Light',
  dark: 'Dark',
  compact: 'Compact',
  default: 'Default',
  comfortable: 'Comfortable',
  newestFirst: 'Newest first',
  oldestFirst: 'Oldest first',
  sender: 'By sender',
  subject: 'By subject',
  size: 'By size',
}

const ROLES: Record<string, string> = {
  drafts: 'Drafts',
  sent: 'Sent',
  junk: 'Junk',
  trash: 'Bin',
  archive: 'Archive',
}

function field(value: unknown, name: string): unknown {
  return typeof value === 'object' && value !== null
    ? (value as Record<string, unknown>)[name]
    : undefined
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

/** What a signature says, without its markup. Parsed into a document that is never shown, so
 *  nothing in it runs or is fetched. */
function excerpt(html: string): string {
  // A line that ends is a space between two words, and `textContent` has nothing there.
  const spaced = html.replace(/<(?:br|\/p|\/div|\/li|\/tr)\b/gi, ' $&')
  const said = new DOMParser()
    .parseFromString(spaced, 'text/html')
    .body.textContent.replace(/\s+/g, ' ')
    .trim()
  if (said === '') return 'A picture'
  return said.length > EXCERPT ? `${said.slice(0, EXCERPT).trimEnd()}…` : said
}

function notifications(value: unknown): string {
  if (field(value, 'enabled') !== true) return 'Off'
  const who = field(value, 'vipOnly') === true ? 'Only from VIPs' : 'All new mail'
  return field(value, 'sound') === true ? `${who}, with sound` : who
}

function preference(name: string, value: unknown): string {
  if (name === 'undoSeconds') return value === 0 ? 'Off' : `${String(value)} seconds`
  if (name === 'junkOnlyMarks') return value === true ? 'Only marks' : 'Moves to Junk'
  if (typeof value === 'boolean') return value ? 'On' : 'Off'
  const said = String(value)
  return CHOICES[said] ?? said
}

/** In two at the first slash, which is all a key of these kinds needs. */
function split(rest: string): [string, string] {
  const at = rest.indexOf('/')
  return at < 0 ? [rest, ''] : [rest.slice(0, at), rest.slice(at + 1)]
}

export function inWords({ key, theirs, ours }: SyncDifference): DifferenceInWords {
  const [kind, about] = split(key)
  const say = (what: string, how: (value: unknown) => string): DifferenceInWords => ({
    key,
    what,
    theirs: how(theirs),
    ours: how(ours),
  })

  switch (kind) {
    case 'account':
      return say(`Name of ${about}`, (value) => text(field(value, 'name')))
    case 'signature':
      return say(`Signature of ${about}`, (value) => excerpt(text(field(value, 'html'))))
    case 'notify':
      return say(`Notifications of ${about}`, notifications)
    case 'role': {
      const [address, role] = split(about)
      const used = ROLES[role] ?? role
      return say(
        `Used as ${used} in ${address.replaceAll('%2F', '/').replaceAll('%25', '%')}`,
        (value) => text(field(value, 'path')),
      )
    }
    case 'flag':
      return say(`Name of the ${about} flag`, text)
    case 'vip':
      return say(about, (value) => (value === 'blocked' ? 'Blocked' : 'VIP'))
    case 'rule':
      return say(`Rule “${text(field(ours, 'name'))}”`, (value) =>
        field(value, 'enabled') === true ? 'On' : 'Off',
      )
    case 'smart':
      return say(`Smart mailbox “${text(field(ours, 'name'))}”`, (value) =>
        text(field(value, 'name')),
      )
    case 'pref':
      return say(PREFERENCES[about] ?? about, (value) => preference(about, value))
    default:
      return say(key, () => '')
  }
}
