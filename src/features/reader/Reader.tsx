import { useEffect, useState } from 'react'
import {
  AlertTriangle,
  ChevronDown,
  CornerUpRight,
  Forward,
  Download,
  Flag,
  Mail,
  Paperclip,
  Reply,
  ReplyAll,
} from 'lucide-react'

import type { AttachmentRow } from '@/lib/generated/AttachmentRow'
import type { MessageFull } from '@/lib/generated/MessageFull'
import { cx } from '@/lib/cx'
import { formatFileSize, formatReaderDate } from '@/lib/date'
import { useThread } from '@/app/queries'

import { AttachmentPreview } from './AttachmentPreview'
import { AttachmentTile } from './AttachmentTile'
import { DraftBanner } from './DraftBanner'
import { JunkBanner } from './JunkBanner'
import { MessageBody } from './MessageBody'
import { useMarkRead } from './useMarkRead'
import { useThreadBodies } from './useBodyPrefetch'
import { attachmentSave, attachmentsSaveAll, composeOpen, reasonFor } from '@/lib/ipc'
import { useToday } from '@/app/useToday'

import { RedirectSheet } from './RedirectSheet'
import { SelectionDeck } from './SelectionDeck'
import { useMailStore } from '@/store/mail'
import {
  Avatar,
  Button,
  EmptyState,
  IconButton,
  Menu,
  MenuItem,
  MenuSeparator,
  ScrollArea,
  Tooltip,
  TooltipGroup,
  useToast,
} from '@/ui'
import { Toolbar, type ToolbarProps } from '@/features/toolbar/Toolbar'

import styles from './Reader.module.css'

interface Address {
  name?: string | null
  address?: string | null
}

/**
 * Recipients arrive as the JSON the store holds, so parsing can fail on anything the sync
 * engine has not normalised yet. Standing rule 13 — degrade visibly, never panic: a header
 * that will not parse shows as undisclosed rather than taking the reader down.
 */
function addressLine(json: string | null): string {
  if (json === null) return 'undisclosed recipients'

  try {
    const parsed: unknown = JSON.parse(json)
    if (!Array.isArray(parsed)) return 'undisclosed recipients'

    const names = (parsed as Address[])
      .map((entry) => entry.name ?? entry.address ?? '')
      .filter((entry) => entry !== '')

    return names.length > 0 ? names.join(', ') : 'undisclosed recipients'
  } catch {
    return 'undisclosed recipients'
  }
}

/** A subject without its Re: and Fwd:, which say nothing about whether it is the same one. */
function bareSubject(subject: string): string {
  return subject
    .replace(/^(\s*(re|fwd?|aw|wg|sv|vs|tr)\s*(\[\d+\])?\s*:)+/i, '')
    .trim()
    .toLowerCase()
}

interface MessageViewProps {
  message: MessageFull
  now: Date
  expanded: boolean
  onToggle: () => void
  /** The newest message in a thread renders expanded and cannot be collapsed away. */
  collapsible: boolean
  /** The title above the stack, to tell whether this message's own subject says anything new. */
  threadSubject: string
  /** The end of the conversation, where answering it is offered. */
  last: boolean
}

function MessageView({
  message,
  now,
  expanded,
  onToggle,
  collapsible,
  threadSubject,
  last,
}: MessageViewProps) {
  const [recipientsOpen, setRecipientsOpen] = useState(false)
  // Per message rather than per thread: opening an attachment on one message in a
  // conversation should not close one already open on another.
  const [previewing, setPreviewing] = useState<AttachmentRow | null>(null)
  const [redirecting, setRedirecting] = useState(false)
  const toast = useToast()
  const sender = message.fromName ?? message.fromAddr ?? 'Unknown sender'
  const ownSubject =
    message.subject !== null && bareSubject(message.subject) !== bareSubject(threadSubject)
      ? message.subject
      : null

  return (
    <article
      data-thread-message={message.id}
      className={cx(styles.message, !expanded && styles.collapsed)}
    >
      <header
        className={styles.messageHeader}
        {...(collapsible
          ? {
              role: 'button',
              tabIndex: 0,
              'aria-expanded': expanded,
              onClick: onToggle,
              onKeyDown: (event: React.KeyboardEvent) => {
                if (event.key === 'Enter' || event.key === ' ') {
                  event.preventDefault()
                  onToggle()
                }
              },
            }
          : {})}
      >
        <Avatar
          name={sender}
          {...(message.fromAddr === null ? {} : { email: message.fromAddr })}
          size="xl"
          className={styles.avatar}
        />

        <div className={styles.identity}>
          <div className={styles.identityLine}>
            <span className={styles.sender}>{sender}</span>
            <span className={styles.address}>{message.fromAddr ?? ''}</span>
          </div>

          {/* Only where it differs. The conversation's subject is the title above the stack, and
              repeating it under every sender was the same line four times in a four-message
              thread. A subject somebody changed on the way is worth saying. */}
          {expanded && ownSubject !== null && (
            <span className={styles.messageSubject}>{ownSubject}</span>
          )}

          {expanded ? (
            <button
              type="button"
              className={styles.recipients}
              aria-expanded={recipientsOpen}
              onClick={(event) => {
                event.stopPropagation()
                setRecipientsOpen((value) => !value)
              }}
            >
              <span>To: {addressLine(message.toJson)}</span>
              <ChevronDown
                className={cx(styles.recipientsChevron, recipientsOpen && styles.chevronOpen)}
                aria-hidden="true"
                strokeWidth={2}
              />
            </button>
          ) : (
            // The collapsed header borrows the preview so the stack reads as a
            // conversation rather than as a column of anonymous name-and-date rows.
            <span className={styles.collapsedPreview}>{message.preview ?? ''}</span>
          )}
        </div>

        <div className={styles.headerMeta}>
          {/* docs/01 §5 — reply, reply-all and forward fade in when the header is hovered.
              They are always laid out; making them enter the layout would move the date
              leftward on hover, which standing rule 6 forbids. */}
          <span className={styles.actions}>
            {/* The attachments, as Mail puts them: a paperclip carrying the count, opening a
                menu of Save All and then each file. It sits before the reply actions because
                it is about this message rather than about answering it. */}
            {message.attachments.length > 0 && (
              <Menu
                label="Attachments"
                trigger={
                  <IconButton
                    icon={Paperclip}
                    // The size of the ones beside it. A size larger, it made the row taller and
                    // dropped the date below the name on every message with an attachment.
                    size="sm"
                    label={`${String(message.attachments.length)} attachment${
                      message.attachments.length === 1 ? '' : 's'
                    }`}
                  />
                }
              >
                <MenuItem
                  label={`Save All (${formatFileSize(
                    message.attachments.reduce((sum, each) => sum + (each.size ?? 0), 0),
                  )})…`}
                  icon={Download}
                  onClick={() => {
                    void attachmentsSaveAll(message.id)
                      .then((result) => {
                        // Cancelled: the user closed the folder picker, and a toast for that
                        // would be the app narrating its own no-op.
                        if (result.directory === null) return

                        toast.show({
                          title:
                            result.failed.length === 0
                              ? `Saved ${String(result.saved)} to ${result.directory}`
                              : `Saved ${String(result.saved)}, ${String(result.failed.length)} could not be written`,
                          // Named rather than counted: "one failed" is not actionable, and the
                          // one that failed is probably the one the user was after.
                          ...(result.failed.length === 0
                            ? {}
                            : { description: result.failed.join(', ') }),
                        })
                      })
                      .catch((error: unknown) => {
                        toast.show({
                          title: 'Those attachments could not be saved',
                          description: reasonFor(error),
                        })
                      })
                  }}
                />

                <MenuSeparator />

                {message.attachments.map((attachment) => (
                  <MenuItem
                    key={attachment.id}
                    label={attachment.filename ?? 'Attachment'}
                    onClick={() => {
                      setPreviewing(attachment)
                    }}
                  />
                ))}
              </Menu>
            )}

            <TooltipGroup>
              <Tooltip
                content="Reply"
                trigger={
                  <IconButton
                    icon={Reply}
                    label="Reply"
                    size="sm"
                    onClick={(event) => {
                      // The header is itself a button that collapses the message.
                      event.stopPropagation()
                      void composeOpen(message.id, 'reply')
                    }}
                  />
                }
              />
              <Tooltip
                content="Reply All"
                trigger={
                  <IconButton
                    icon={ReplyAll}
                    label="Reply All"
                    size="sm"
                    onClick={(event) => {
                      event.stopPropagation()
                      void composeOpen(message.id, 'replyAll')
                    }}
                  />
                }
              />
              <Tooltip
                content="Forward"
                trigger={
                  <IconButton
                    icon={Forward}
                    label="Forward"
                    size="sm"
                    onClick={(event) => {
                      event.stopPropagation()
                      void composeOpen(message.id, 'forward')
                    }}
                  />
                }
              />
              <Tooltip
                content="Redirect"
                trigger={
                  <IconButton
                    icon={CornerUpRight}
                    label="Redirect"
                    size="sm"
                    onClick={(event) => {
                      event.stopPropagation()
                      setRedirecting(true)
                    }}
                  />
                }
              />
            </TooltipGroup>
          </span>

          {/* Last, so it ends on the column's edge. The actions are laid out whether or not they
              are showing, and with the date before them there was a hole at the end of every
              header, 130px wide. */}
          <span className={styles.date}>
            {formatReaderDate(new Date(message.dateSent * 1000), now)}
          </span>
        </div>
      </header>

      {expanded && recipientsOpen && (
        <dl className={styles.recipientDetail}>
          <dt>To</dt>
          <dd>{addressLine(message.toJson)}</dd>
          {message.ccJson !== null && (
            <>
              <dt>Cc</dt>
              <dd>{addressLine(message.ccJson)}</dd>
            </>
          )}
        </dl>
      )}

      {expanded && (
        <>
          {/* Above the body, not below it. The point of the banner is to be read *before* the
              message it is about — a warning underneath a phishing attempt has already lost. */}
          <JunkBanner message={message} />
          <DraftBanner message={message} />

          {/* docs/03 §6. The body is rendered in a sandboxed frame from HTML the core has
              sanitised — never interpolated into this document, where it would inherit the
              app's own origin and privileges. */}
          <MessageBody messageId={message.id} className={styles.body} />

          {message.attachments.length > 0 && (
            <div className={styles.attachments}>
              {message.attachments.map((attachment) => (
                <AttachmentTile
                  key={attachment.id}
                  attachment={attachment}
                  onOpen={() => {
                    setPreviewing(attachment)
                  }}
                  onSave={() => {
                    void attachmentSave(attachment.id).catch((error: unknown) => {
                      // Surfaced rather than swallowed: a save that quietly fails leaves the
                      // user looking in a folder for a file that was never written.
                      toast.show({
                        title: 'That attachment could not be saved',
                        description: reasonFor(error),
                      })
                    })
                  }}
                />
              ))}
            </div>
          )}

          {last && (
            <div className={styles.answer}>
              <Button
                variant="bordered"
                icon={Reply}
                onClick={() => {
                  void composeOpen(message.id, 'reply')
                }}
              >
                Reply
              </Button>
              <Button
                variant="bordered"
                icon={ReplyAll}
                onClick={() => {
                  void composeOpen(message.id, 'replyAll')
                }}
              >
                Reply All
              </Button>
              <Button
                variant="bordered"
                icon={Forward}
                onClick={() => {
                  void composeOpen(message.id, 'forward')
                }}
              >
                Forward
              </Button>
            </div>
          )}

          {previewing !== null && (
            <AttachmentPreview
              attachmentId={previewing.id}
              filename={previewing.filename ?? 'Attachment'}
              onClose={() => {
                setPreviewing(null)
              }}
            />
          )}
        </>
      )}

      <RedirectSheet
        open={redirecting}
        onOpenChange={setRedirecting}
        messageId={message.id}
        subject={message.subject ?? ''}
      />
    </article>
  )
}

/**
 * The reader pane. docs/01 §5, docs/02 §6.4, corrected against `assets/reference/`.
 *
 * A thread renders as a vertical stack, oldest at the top, every message collapsed to a
 * single header line except the newest — docs/01 §4. That is the behaviour that makes a
 * fifteen-message thread readable instead of a wall, and it is the one most Windows
 * clients skip in favour of showing only the latest message.
 *
 * The subject is the title of the pane, above the stack. docs/01 §5 always drew it that way;
 * from Phase 2 it was instead the second line of the header block, at body size, because
 * macOS 26 puts it there. docs/08 §5 went back: a reader with nothing in it larger than 13px
 * has no place for the eye to start.
 *
 * The pane carries the action toolbar as its own header, at the shared toolbar height, so
 * it lines up with the sidebar's and the list's.
 */
export interface ReaderProps {
  toolbar: ToolbarProps
}

export function Reader({ toolbar }: ReaderProps) {
  const selectedMessageIds = useMailStore((state) => state.selectedMessageIds)
  const [expandedIds, setExpandedIds] = useState<number[]>([])

  const now = useToday()
  const only = selectedMessageIds.length === 1 ? selectedMessageIds[0] : undefined

  // Threading is populated by the sync engine in Phase 5; until then a thread is the one
  // message, and thread_get returns exactly that. The reader is written for the general
  // case either way, so nothing here changes when real threads arrive.
  const { data: messages = [], isError: threadFailed } = useThread(only ?? null)

  // Whatever the reader shows must be what gets fetched. The list prefetch cannot cover this:
  // a thread reaches across mailboxes, so a message in the conversation may never appear as a
  // row. See `useThreadBodies`.
  useThreadBodies(messages)

  // Marks what is on screen as read, after a pause. Nothing did this before: opening a message
  // left it bold for ever and the unread badge never came down.
  useMarkRead(messages)

  const newestId = messages[messages.length - 1]?.id

  // The first message's, which is the one without the Re:.
  const threadSubject = messages[0]?.subject ?? '(no subject)'

  // Ctrl+↑ / Ctrl+↓, dispatched from the shell into the store. `null` means the newest, which
  // is the one expanded by default, so the position only becomes explicit once somebody moves.
  const focusedInThread = useMailStore((state) => state.focusedInThread)

  // Expanded and brought into view when the position moves. A conversation is a stack of
  // collapsed headers with one message open; moving to a collapsed one without opening it
  // would look like nothing had happened.
  useEffect(() => {
    if (focusedInThread === null) return

    const element = document.querySelector<HTMLElement>(
      `[data-thread-message="${String(focusedInThread)}"]`,
    )

    element?.scrollIntoView({ block: 'nearest' })
  }, [focusedInThread])

  return (
    <div className={styles.pane}>
      <header className={styles.header}>
        <Toolbar {...toolbar} />
      </header>

      {selectedMessageIds.length > 1 ? (
        // Several rows caught at once: the fanned deck, not a blank pane with a number on it.
        // Checked before the thread, and not as a third case below it, because `useThread` is
        // disabled for a multi-selection — there is no conversation to open — so falling
        // through would always land on the empty state and read like an error.
        <SelectionDeck ids={selectedMessageIds} />
      ) : messages.length > 0 ? (
        <>
          <ScrollArea className={styles.reader}>
            <div className={styles.sheet}>
              <div className={styles.titleBlock}>
                <h2 className={styles.title}>{threadSubject}</h2>
                {messages.length > 1 && <p className={styles.count}>{messages.length} messages</p>}
              </div>

              {messages.some((message) => message.flagged) && (
                <div className={styles.banner} data-tone="flag">
                  {/* A flag, not the shield Junk uses: the banner said "flagged" in the one
                      picture the app reserves for "this might be junk" (L42). */}
                  <Flag className={styles.bannerIcon} aria-hidden="true" strokeWidth={1.5} />
                  <span>This conversation is flagged.</span>
                </div>
              )}

              {messages.map((message) => (
                <MessageView
                  key={message.id}
                  message={message}
                  now={now}
                  expanded={
                    message.id === focusedInThread ||
                    (focusedInThread === null && message.id === newestId) ||
                    expandedIds.includes(message.id)
                  }
                  collapsible={message.id !== newestId}
                  threadSubject={threadSubject}
                  last={message.id === newestId}
                  onToggle={() => {
                    setExpandedIds((current) =>
                      current.includes(message.id)
                        ? current.filter((id) => id !== message.id)
                        : [...current, message.id],
                    )
                  }}
                />
              ))}
            </div>
          </ScrollArea>
        </>
      ) : (
        // docs/02 §6.10 — centred glyph plus title, both tertiary. Never a spinner.
        //
        // Through EmptyState rather than hand-rolled, so this pane announces itself to a screen
        // reader like every other one. Selecting a message and then deselecting it is otherwise
        // completely silent: the pane empties and nothing says so.
        <EmptyState
          className={styles.empty}
          variant="hero"
          icon={threadFailed ? AlertTriangle : Mail}
          title={
            // A failed read is not an empty selection. Saying "No Message Selected" while a
            // message plainly is selected tells the user they clicked wrong, and sends them
            // clicking again at something that will fail the same way.
            threadFailed ? 'This conversation could not be loaded' : 'No Message Selected'
          }
          description={threadFailed ? 'The mail store could not be read.' : undefined}
        />
      )}
    </div>
  )
}
