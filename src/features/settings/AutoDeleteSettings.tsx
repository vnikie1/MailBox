import { useEffect, useId, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'

import { useAccounts } from '@/app/queries'
import {
  autoDeleteActivity,
  autoDeleteAdd,
  autoDeleteAddList,
  autoDeleteIgnoreKept,
  autoDeleteKeepAdd,
  autoDeleteKeepRemove,
  autoDeleteList,
  autoDeletePreview,
  autoDeleteRemove,
  autoDeleteRun,
  autoDeleteSetEnabled,
  autoDeleteSetTimes,
  autoDeleteStatus,
  onAutoDeleteChanged,
} from '@/lib/autodelete'
import { onSyncStatus } from '@/lib/carry'
import type { AutoDeleteStatus } from '@/lib/generated/AutoDeleteStatus'
import type { AutoDeleteTimes } from '@/lib/generated/AutoDeleteTimes'
import { reasonFor } from '@/lib/ipc'
import { Button, Select, Sheet, TextField, useToast } from '@/ui'

import {
  ageFrom,
  AGES,
  ageValue,
  fromField,
  helpersInWords,
  intervalFrom,
  INTERVALS,
  intervalValue,
  lastInWords,
  moved,
  nextInWords,
  reachInWords,
  staysInWords,
  timeOfDay,
  when,
  withCurrent,
} from './autoDeleteWords'
import { Field, Form } from './SettingsForm'
import page from './AutoDeleteSettings.module.css'
import styles from './settings.module.css'

/**
 * Settings → Auto-Delete. docs/settings-format.md, "Auto-Delete".
 *
 * Each account has a list of its own. Whether it is on is for this PC alone: the lists come from
 * the user's other computers, and the switch never does.
 */

const KEY = 'autodelete'

/** How often the words about "next" and "about to" are looked at again. */
const TICK_MS = 15_000

function useAutoDelete(accountId: number | null) {
  const client = useQueryClient()
  const status = useQuery({
    queryKey: [KEY, 'status', accountId],
    queryFn: () => (accountId === null ? null : autoDeleteStatus(accountId)),
  })
  const activity = useQuery({
    queryKey: [KEY, 'activity', accountId],
    queryFn: () => (accountId === null ? [] : autoDeleteActivity(accountId)),
  })

  useEffect(() => {
    let cancelled = false
    const stops: (() => void)[] = []
    const refresh = () => {
      void client.invalidateQueries({ queryKey: [KEY] })
    }

    // Also when Sync has something new: who else does this, and when they last did.
    for (const listen of [onAutoDeleteChanged, onSyncStatus]) {
      void listen(refresh).then((unlisten) => {
        if (cancelled) unlisten()
        else stops.push(unlisten)
      })
    }
    return () => {
      cancelled = true
      stops.forEach((stop) => {
        stop()
      })
    }
  }, [client])

  return { status: status.data ?? null, activity: activity.data ?? [] }
}

function useNow(): Date {
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    const timer = setInterval(() => {
      setNow(new Date())
    }, TICK_MS)
    return () => {
      clearInterval(timer)
    }
  }, [])
  return now
}

type Open =
  { sheet: 'preview' } | { sheet: 'several' } | { sheet: 'shared'; pattern: string } | null

export function AutoDeleteSettings() {
  const { data: all = [] } = useAccounts()
  const accounts = all.filter((account) => account.provider !== 'local')

  const [chosen, setChosen] = useState<number | null>(null)
  const accountId = accounts.find((account) => account.id === chosen)?.id ?? accounts[0]?.id ?? null
  const { status, activity } = useAutoDelete(accountId)

  if (accounts.length === 0) {
    return (
      <section className={styles.section}>
        <p className={styles.intro}>Add an account first.</p>
      </section>
    )
  }

  return (
    <>
      <section className={styles.section}>
        <p className={styles.intro}>
          Mail from the senders you choose goes to the Bin by itself. It is never erased, and mail
          you have flagged always stays.
        </p>

        <Form>
          <Field
            label="Account"
            htmlFor="autodelete-account"
            hint="Each account has its own senders and its own times."
          >
            <Select
              id="autodelete-account"
              label="Account"
              hideLabel
              options={accounts.map((account) => ({ value: account.id, label: account.email }))}
              value={accountId}
              onValueChange={setChosen}
            />
          </Field>
        </Form>
      </section>

      {/* Of its own for every account, so that nothing half typed goes to another one. */}
      {status !== null && <OneAccount key={status.accountId} status={status} />}

      {activity.length > 0 && (
        <section className={styles.section}>
          <h2 className={styles.heading}>Activity</h2>
          <Activity entries={activity} />
          <p className={styles.hint}>
            To keep a message, move it back out of the Bin. It is not deleted automatically again.
          </p>
        </section>
      )}
    </>
  )
}

function OneAccount({ status }: { status: AutoDeleteStatus }) {
  const client = useQueryClient()
  const toast = useToast()
  const now = useNow()
  const { accountId } = status

  const [open, setOpen] = useState<Open>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const close = () => {
    setOpen(null)
  }

  /** One thing at a time, with its failure said on the page. */
  const run = (work: () => Promise<void>) => {
    setBusy(true)
    setError(null)
    void work()
      .catch((cause: unknown) => {
        setError(reasonFor(cause))
      })
      .finally(() => {
        setBusy(false)
        void client.invalidateQueries({ queryKey: [KEY] })
      })
  }

  const runNow = () => {
    run(async () => {
      const count = await autoDeleteRun(accountId)
      toast.show({
        title: count === 0 ? 'Nothing to delete' : 'Moved to the Bin',
        description:
          count === 0
            ? 'There is no new mail from the senders in your list.'
            : sentence(moved(count)),
      })
    })
  }

  const last = lastInWords(status, now)
  const helpers = helpersInWords(status)

  return (
    <>
      <section className={styles.section}>
        <Form>
          <Field
            hint={
              <>
                It runs while Halcyon is open on this PC. A time missed by less than six hours is
                made up when Halcyon is next open.
                {helpers !== null && ` ${helpers}`}
              </>
            }
          >
            <label className={styles.choice}>
              <input
                type="checkbox"
                className={styles.checkbox}
                checked={status.enabled}
                disabled={busy}
                onChange={(event) => {
                  const { checked } = event.target
                  run(() => autoDeleteSetEnabled(accountId, checked))
                }}
              />
              Delete mail from chosen senders automatically
            </label>
            <p className={page.text} role="status">
              {nextInWords(status, now)}
            </p>
            {last !== null && <p className={page.text}>{last}</p>}
            {status.trouble !== null && (
              <p className={page.trouble}>
                {status.isRetrying && 'The last try did not work. '}
                {status.trouble}
              </p>
            )}
            <div className={styles.row}>
              <Button
                disabled={busy || status.senders.length === 0}
                onClick={() => {
                  setOpen({ sheet: 'preview' })
                }}
              >
                See What Would Go…
              </Button>
              <Button
                disabled={busy || status.isRunning || status.senders.length === 0}
                onClick={runNow}
              >
                Run Now
              </Button>
            </div>
          </Field>
        </Form>
        {/* Always there, so that nothing moves when it has something to say. */}
        <p className={styles.status} role="status">
          {error ?? (busy ? 'Just a moment…' : '')}
        </p>
      </section>

      <Senders status={status} busy={busy} run={run} onOpen={setOpen} />
      <Times status={status} busy={busy} run={run} />
      <Keep status={status} busy={busy} run={run} />

      {open?.sheet === 'preview' && (
        <PreviewSheet
          accountId={accountId}
          onClose={close}
          onRun={() => {
            close()
            runNow()
          }}
        />
      )}
      {open?.sheet === 'several' && <SeveralSheet accountId={accountId} onClose={close} />}
      {open?.sheet === 'shared' && (
        <Sheet
          open
          onOpenChange={(next) => {
            if (!next) close()
          }}
          title={`Delete mail from everybody at ${open.pattern}?`}
          description="Anybody can have an address there, including people you know. To delete mail from one of them, add the whole address instead."
          footer={
            <>
              <Button onClick={close}>Cancel</Button>
              <Button
                variant="destructive"
                onClick={() => {
                  const { pattern } = open
                  close()
                  run(async () => {
                    await autoDeleteAdd(accountId, pattern, true)
                  })
                }}
              >
                {`Add ${open.pattern}`}
              </Button>
            </>
          }
        />
      )}
    </>
  )
}

interface PartProps {
  status: AutoDeleteStatus
  busy: boolean
  run: (work: () => Promise<void>) => void
}

function Senders({ status, busy, run, onOpen }: PartProps & { onOpen: (open: Open) => void }) {
  const { accountId, senders } = status
  const [text, setText] = useState('')
  const toast = useToast()

  const add = () => {
    if (text.trim() === '') return
    run(async () => {
      const added = await autoDeleteAdd(accountId, text, false)
      setText('')
      if (added.outcome === 'shared') onOpen({ sheet: 'shared', pattern: added.pattern })
    })
  }

  return (
    <section className={styles.section}>
      <h2 className={styles.heading}>Senders</h2>
      <Form>
        <Field
          label="Delete mail from"
          hint="An address is that sender only. A domain, such as example.com, is everybody there. A * stands for anything, as in shop*.com."
        >
          {senders.length > 0 && (
            <ul className={page.list}>
              {senders.map((sender) => (
                <li key={sender.pattern} className={page.item}>
                  <span className={page.sender}>
                    <span className={page.name} title={sender.pattern}>
                      {sender.pattern}
                    </span>
                    <span className={styles.hint}>
                      {reachInWords(sender.reach, sender.pattern)}
                    </span>
                  </span>
                  <label className={styles.choice}>
                    <input
                      type="checkbox"
                      className={styles.checkbox}
                      checked={sender.ignoresKept}
                      disabled={busy}
                      aria-label={`Delete mail from ${sender.pattern} even if kept`}
                      onChange={(event) => {
                        const { checked } = event.target
                        run(() => autoDeleteIgnoreKept(accountId, sender.pattern, checked))
                      }}
                    />
                    Even if kept
                  </label>
                  <Button
                    variant="plain"
                    aria-label={`Remove ${sender.pattern}`}
                    disabled={busy}
                    onClick={() => {
                      run(() => autoDeleteRemove(accountId, sender.pattern))
                    }}
                  >
                    Remove
                  </Button>
                </li>
              ))}
            </ul>
          )}

          <form
            className={page.add}
            onSubmit={(event) => {
              event.preventDefault()
              add()
            }}
          >
            <TextField
              label="New sender"
              hideLabel
              className={page.field}
              placeholder="news@example.com or example.com"
              value={text}
              onChange={(event) => {
                setText(event.target.value)
              }}
            />
            <Button type="submit" disabled={busy || text.trim() === ''}>
              Add
            </Button>
          </form>
          <div className={styles.row}>
            <Button
              disabled={busy}
              onClick={() => {
                onOpen({ sheet: 'several' })
              }}
            >
              Add Several…
            </Button>
            <Button
              disabled={busy || (senders.length === 0 && status.keep.length === 0)}
              onClick={() => {
                run(async () => {
                  await navigator.clipboard.writeText(await autoDeleteList(accountId))
                  toast.show({ title: 'List copied' })
                })
              }}
            >
              Copy List
            </Button>
          </div>
        </Field>
      </Form>
    </section>
  )
}

function Times({ status, busy, run }: PartProps) {
  const { accountId, hours, times, every } = status
  const [adding, setAdding] = useState('')

  const set = (change: Partial<AutoDeleteTimes>) => {
    run(() => autoDeleteSetTimes(accountId, { hours, times, every, ...change }))
  }

  return (
    <section className={styles.section}>
      <h2 className={styles.heading}>When</h2>
      <Form>
        <Field label="Every day at">
          {times.length > 0 && (
            <ul className={page.list}>
              {times.map((time) => (
                <li key={time} className={page.item}>
                  <span className={page.name}>{timeOfDay(time)}</span>
                  <Button
                    variant="plain"
                    aria-label={`Remove ${timeOfDay(time)}`}
                    disabled={busy}
                    onClick={() => {
                      set({ times: times.filter((other) => other !== time) })
                    }}
                  >
                    Remove
                  </Button>
                </li>
              ))}
            </ul>
          )}
          <form
            className={styles.row}
            onSubmit={(event) => {
              event.preventDefault()
              const time = fromField(adding)
              if (time === null) return
              setAdding('')
              set({ times: [...times.filter((other) => other !== time), time] })
            }}
          >
            <TextField
              type="time"
              label="New time"
              hideLabel
              value={adding}
              onChange={(event) => {
                setAdding(event.target.value)
              }}
            />
            <Button type="submit" disabled={busy || fromField(adding) === null}>
              Add Time
            </Button>
          </form>
        </Field>

        <Field label="And every" htmlFor="autodelete-every">
          <Select
            id="autodelete-every"
            label="And every"
            hideLabel
            disabled={busy}
            options={withCurrent(INTERVALS, intervalValue(every), `${String(every)} minutes`)}
            value={intervalValue(every)}
            onValueChange={(value) => {
              set({ every: intervalFrom(value) })
            }}
          />
        </Field>

        <Field
          label="Delete mail that arrived"
          htmlFor="autodelete-hours"
          hint="Older mail is left where it is, even from the same sender."
        >
          <Select
            id="autodelete-hours"
            label="Delete mail that arrived"
            hideLabel
            disabled={busy}
            options={withCurrent(AGES, ageValue(hours), `In the last ${String(hours)} hours`)}
            value={ageValue(hours)}
            onValueChange={(value) => {
              set({ hours: ageFrom(value) })
            }}
          />
        </Field>
      </Form>
    </section>
  )
}

function Keep({ status, busy, run }: PartProps) {
  const { accountId, keep } = status
  const [text, setText] = useState('')

  return (
    <section className={styles.section}>
      <h2 className={styles.heading}>What stays</h2>
      <Form>
        <Field
          label="Keep when the subject has"
          hint="Mail from a sender above stays if its subject has any of these words. Mail you have flagged always stays, whoever sent it, and so does mail you have set a reminder for on this PC."
        >
          {keep.length > 0 && (
            <ul className={page.list}>
              {keep.map((word) => (
                <li key={word} className={page.item}>
                  <span className={page.name}>{word}</span>
                  <Button
                    variant="plain"
                    aria-label={`Remove ${word}`}
                    disabled={busy}
                    onClick={() => {
                      run(() => autoDeleteKeepRemove(accountId, word))
                    }}
                  >
                    Remove
                  </Button>
                </li>
              ))}
            </ul>
          )}
          <form
            className={page.add}
            onSubmit={(event) => {
              event.preventDefault()
              if (text.trim() === '') return
              run(async () => {
                await autoDeleteKeepAdd(accountId, text)
                setText('')
              })
            }}
          >
            <TextField
              label="New word"
              hideLabel
              className={page.field}
              placeholder="your order"
              value={text}
              onChange={(event) => {
                setText(event.target.value)
              }}
            />
            <Button type="submit" disabled={busy || text.trim() === ''}>
              Add
            </Button>
          </form>
        </Field>
      </Form>
    </section>
  )
}

function Activity({
  entries,
}: {
  entries: { id: number; movedAt: number; from: string; subject: string; wasRefused: boolean }[]
}) {
  const now = new Date()
  return (
    <div className={page.scroll} tabIndex={0} role="group" aria-label="What was moved">
      <table className={page.table}>
        <thead>
          <tr>
            <th scope="col">When</th>
            <th scope="col">From</th>
            <th scope="col">Subject</th>
          </tr>
        </thead>
        <tbody>
          {entries.map((entry) => (
            <tr key={entry.id}>
              <td>
                {sentence(when(entry.movedAt, now))}
                {entry.wasRefused && ' (not moved)'}
              </td>
              <td>{entry.from}</td>
              <td>{entry.subject === '' ? 'No subject' : entry.subject}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

function PreviewSheet({
  accountId,
  onClose,
  onRun,
}: {
  accountId: number
  onClose: () => void
  onRun: () => void
}) {
  const { data, error } = useQuery({
    queryKey: [KEY, 'preview', accountId],
    queryFn: () => autoDeletePreview(accountId),
    // Always as it is now.
    staleTime: 0,
    gcTime: 0,
  })
  const going = data?.filter((message) => message.stays === null).length ?? 0

  return (
    <Sheet
      open
      onOpenChange={(next) => {
        if (!next) onClose()
      }}
      title="What would go"
      description={
        data === undefined
          ? 'Looking…'
          : data.length === 0
            ? 'There is no new mail from the senders in your list.'
            : `${String(going)} of ${String(data.length)} would go to the Bin now. Nothing has been moved yet.`
      }
      footer={
        <>
          <Button onClick={onClose}>Close</Button>
          <Button variant="filled" disabled={going === 0} onClick={onRun}>
            Move to Bin
          </Button>
        </>
      }
    >
      {error !== null && <p className={styles.status}>{reasonFor(error)}</p>}
      {data !== undefined && data.length > 0 && (
        <div className={page.scroll} tabIndex={0} role="group" aria-label="What would go">
          <table className={page.table}>
            <thead>
              <tr>
                <th scope="col">From</th>
                <th scope="col">Subject</th>
                <th scope="col">What happens</th>
              </tr>
            </thead>
            <tbody>
              {data.map((message) => (
                <tr key={message.id}>
                  <td>{message.from}</td>
                  <td>{message.subject === '' ? 'No subject' : message.subject}</td>
                  <td>{staysInWords(message.stays)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Sheet>
  )
}

function SeveralSheet({ accountId, onClose }: { accountId: number; onClose: () => void }) {
  const client = useQueryClient()
  const id = useId()
  const [text, setText] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [result, setResult] = useState<{ added: number; leftOut: string[] } | null>(null)

  const add = () => {
    setBusy(true)
    setError(null)
    void autoDeleteAddList(accountId, text)
      .then((done) => {
        void client.invalidateQueries({ queryKey: [KEY] })
        if (done.leftOut.length === 0) onClose()
        else setResult(done)
      })
      .catch((cause: unknown) => {
        setError(reasonFor(cause))
      })
      .finally(() => {
        setBusy(false)
      })
  }

  if (result !== null) {
    return (
      <Sheet
        open
        onOpenChange={(next) => {
          if (!next) onClose()
        }}
        title={result.added === 0 ? 'Nothing was added' : `${String(result.added)} added`}
        description="These were left out:"
        footer={
          <Button variant="filled" onClick={onClose}>
            Done
          </Button>
        }
      >
        <div className={page.scroll} tabIndex={0} role="group" aria-label="What was left out">
          <ul className={page.list}>
            {result.leftOut.map((why, index) => (
              <li key={index} className={page.text}>
                {why}
              </li>
            ))}
          </ul>
        </div>
      </Sheet>
    )
  }

  return (
    <Sheet
      open
      onOpenChange={(next) => {
        if (!next && !busy) onClose()
      }}
      title="Add several senders"
      description="One in each line. “keep: your order” adds a word that keeps mail, and “no-keep: example.com” a sender whose mail goes regardless."
      footer={
        <>
          <Button disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button variant="filled" disabled={busy || text.trim() === ''} onClick={add}>
            Add
          </Button>
        </>
      }
    >
      <textarea
        id={id}
        aria-label="Senders, one in each line"
        className={page.lines}
        value={text}
        spellCheck={false}
        onChange={(event) => {
          setText(event.target.value)
        }}
      />
      <p className={styles.status} role="status">
        {error ?? ''}
      </p>
    </Sheet>
  )
}

const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1)
