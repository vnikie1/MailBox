import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from 'react'
import { Search } from 'lucide-react'

import { cx } from '@/lib/cx'
import { Sheet } from '@/ui'

import { matchCommands, type PaletteCommand } from './commands'

import styles from './CommandPalette.module.css'

export interface CommandPaletteProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  commands: PaletteCommand[]
}

/**
 * Ctrl+K: type what you want to do, or where you want to go. docs/08 §7.
 *
 * Every action in the app has a shortcut, and a shortcut only helps whoever has learnt it. This
 * is the way in for everybody else — and it shows the shortcut beside each action, so using it
 * is also how they are learnt.
 *
 * The focus never leaves the field. The rows are a listbox the field points into with
 * `aria-activedescendant`, so arrowing announces the row while typing still types.
 */
export function CommandPalette({ open, onOpenChange, commands }: CommandPaletteProps) {
  const [query, setQuery] = useState('')
  const [highlighted, setHighlighted] = useState(0)
  const listRef = useRef<HTMLDivElement>(null)
  const listId = useId()

  // Empty each time. What was typed last time is not what is wanted this time.
  useEffect(() => {
    if (open) {
      setQuery('')
      setHighlighted(0)
    }
  }, [open])

  const matches = useMemo(() => matchCommands(commands, query), [commands, query])
  const rowId = (index: number) => `${listId}-${String(index)}`

  const run = (command: PaletteCommand | undefined) => {
    // Nothing matched: Enter does nothing, rather than the first thing in the list.
    if (command === undefined) return
    onOpenChange(false)
    command.run()
  }

  const move = (to: number) => {
    if (matches.length === 0) return
    // Round the ends: from the top, one Up is the last row.
    const next = (to + matches.length) % matches.length
    setHighlighted(next)
    listRef.current
      ?.querySelector(`[data-index="${String(next)}"]`)
      ?.scrollIntoView({ block: 'nearest' })
  }

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      move(highlighted + 1)
    } else if (event.key === 'ArrowUp') {
      event.preventDefault()
      move(highlighted - 1)
    } else if (event.key === 'Enter') {
      event.preventDefault()
      run(matches[highlighted])
    }
  }

  return (
    <Sheet
      open={open}
      onOpenChange={onOpenChange}
      title="Command palette"
      placement="top"
      className={styles.palette}
    >
      <div className={styles.field}>
        <Search className={styles.fieldIcon} aria-hidden="true" strokeWidth={1.75} />
        <input
          className={styles.input}
          role="combobox"
          aria-label="Command or mailbox"
          aria-expanded
          aria-controls={listId}
          aria-autocomplete="list"
          {...(matches.length === 0 ? {} : { 'aria-activedescendant': rowId(highlighted) })}
          placeholder="Do something, or go to a mailbox"
          autoComplete="off"
          spellCheck={false}
          autoFocus
          value={query}
          onChange={(event) => {
            setQuery(event.target.value)
            setHighlighted(0)
            listRef.current?.scrollTo({ top: 0 })
          }}
          onKeyDown={onKeyDown}
        />
      </div>

      <div ref={listRef} id={listId} role="listbox" aria-label="Commands" className={styles.list}>
        {matches.map((command, index) => {
          const Icon = command.icon
          const heading = command.group !== matches[index - 1]?.group

          return (
            <div key={command.id} role="presentation">
              {heading && (
                <div className={styles.heading} role="presentation">
                  {command.group}
                </div>
              )}
              <div
                id={rowId(index)}
                role="option"
                aria-selected={index === highlighted}
                data-index={index}
                className={cx(styles.row, index === highlighted && styles.highlighted)}
                // Moved, not entered: a list that changes under a still pointer must not take the
                // highlight from the row the typing chose.
                onMouseMove={() => {
                  setHighlighted(index)
                }}
                onMouseDown={(event) => {
                  event.preventDefault()
                }}
                onClick={() => {
                  run(command)
                }}
              >
                <Icon className={styles.icon} aria-hidden="true" strokeWidth={1.75} />
                <span className={styles.label}>{command.label}</span>
                {command.detail !== undefined && (
                  <span className={styles.detail}>{command.detail}</span>
                )}
              </div>
            </div>
          )
        })}
      </div>

      {matches.length === 0 && (
        <p className={styles.empty} role="status">
          Nothing matches that.
        </p>
      )}
    </Sheet>
  )
}
