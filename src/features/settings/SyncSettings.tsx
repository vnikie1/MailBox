import { useEffect, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'

import { useAccounts } from '@/app/queries'
import { AccountAssistant } from '@/features/accounts/AccountAssistant'
import {
  carryBackupPick,
  carryBackupRestore,
  carryBackupSave,
  carryCode,
  carryEnter,
  carryForgetComputer,
  carryNewCode,
  carryNotHere,
  carryNow,
  carryPeek,
  carryStatus,
  carryTurnOff,
  carryTurnOn,
  onSyncStatus,
} from '@/lib/carry'
import type { SyncSide } from '@/lib/generated/SyncSide'
import type { SyncStatus } from '@/lib/generated/SyncStatus'
import { codeFor, reasonFor } from '@/lib/ipc'
import { Button, Select, Sheet, TextField, useToast } from '@/ui'

import { Field, Form } from './SettingsForm'
import { inWords, type DifferenceInWords } from './syncDifferences'
import styles from './settings.module.css'
import page from './SyncSettings.module.css'

/**
 * Settings → Sync. docs/settings-format.md.
 *
 * What it has to get across is short: the settings are kept in one of the user's own mailboxes,
 * nobody can read them there, and the recovery code is the only way in for another computer. The
 * code is therefore shown once without being asked for, when it is made, and can be shown again
 * for as long as Sync is on.
 */

const STATUS_KEY = ['carry', 'status']

function useSyncStatus(): SyncStatus | undefined {
  const client = useQueryClient()
  const { data } = useQuery({ queryKey: STATUS_KEY, queryFn: carryStatus })

  useEffect(() => {
    let cancelled = false
    let stop: (() => void) | undefined

    void onSyncStatus(() => {
      void client.invalidateQueries({ queryKey: STATUS_KEY })
    }).then((unlisten) => {
      if (cancelled) unlisten()
      else stop = unlisten
    })

    return () => {
      cancelled = true
      stop?.()
    }
  }, [client])

  return data
}

/** The sheet that is open, and what it is about. */
type Open =
  | { sheet: 'code'; code: string; isNew: boolean }
  | { sheet: 'enter'; accountId: number }
  | { sheet: 'newCode' }
  | { sheet: 'turnOff' }
  | { sheet: 'save' }
  | { sheet: 'restore'; path: string }
  | null

export function SyncSettings() {
  const status = useSyncStatus()
  const client = useQueryClient()
  const toast = useToast()
  const { data: all = [] } = useAccounts()

  const [open, setOpen] = useState<Open>(null)
  const [signIn, setSignIn] = useState<string | null>(null)
  const [chosen, setChosen] = useState<number | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const close = () => {
    setOpen(null)
  }
  const refresh = () => client.invalidateQueries({ queryKey: STATUS_KEY })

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
        void refresh()
      })
  }

  if (status === undefined) return null

  const nameOf = (id: number) => {
    const account = all.find((entry) => entry.id === id)
    return account === undefined ? 'an account' : account.email
  }
  const accountId = chosen ?? status.foundIn[0] ?? all[0]?.id ?? null
  const isOn = status.accountId !== null

  const turnOn = (id: number) => {
    run(async () => {
      try {
        const code = await carryTurnOn(id, false)
        setOpen({ sheet: 'code', code, isNew: true })
      } catch (cause) {
        // Another computer was here first. Its code is what is needed, and not a second copy.
        if (codeFor(cause) !== 'alreadyThere') throw cause
        setOpen({ sheet: 'enter', accountId: id })
      }
    })
  }

  return (
    <>
      <section className={styles.section}>
        <p className={styles.intro}>
          Sync keeps your account names, signatures, rules, VIPs and other settings the same on all
          your computers. They are kept in one of your own mailboxes, encrypted, so only you can
          read them. Your passwords and your mail are never in them.
        </p>

        <Form>
          {status.foundIn.map((id) => (
            <Field key={id} label="Found">
              <p className={page.text}>Another computer keeps its settings in {nameOf(id)}.</p>
              <Button
                disabled={busy}
                onClick={() => {
                  setOpen({ sheet: 'enter', accountId: id })
                }}
              >
                Use These Settings…
              </Button>
            </Field>
          ))}

          {!isOn && (
            <Field
              label="Keep them in"
              htmlFor="sync-account"
              hint={
                all.length === 0
                  ? 'Add an account first.'
                  : 'Halcyon makes a mailbox there called “Halcyon Settings”.'
              }
            >
              <div className={styles.row}>
                <Select
                  id="sync-account"
                  label="Keep them in"
                  hideLabel
                  options={all.map((account) => ({ value: account.id, label: account.email }))}
                  value={accountId}
                  onValueChange={setChosen}
                  disabled={all.length === 0 || busy}
                />
                <Button
                  variant="filled"
                  disabled={accountId === null || busy}
                  onClick={() => {
                    if (accountId !== null) turnOn(accountId)
                  }}
                >
                  Turn On…
                </Button>
              </div>
            </Field>
          )}

          {status.accountId !== null && (
            <>
              <Field label="Kept in">
                <p className={page.text}>{nameOf(status.accountId)}</p>
              </Field>

              <Field label="Last synced">
                <p className={page.text}>{whenSynced(status.lastSynced)}</p>
                {status.trouble !== null && (
                  <p className={page.trouble} role="status">
                    {status.trouble.message}
                  </p>
                )}
                <div className={styles.row}>
                  {status.trouble?.code === 'otherCode' && (
                    <Button
                      variant="filled"
                      disabled={busy}
                      onClick={() => {
                        if (status.accountId !== null) {
                          setOpen({ sheet: 'enter', accountId: status.accountId })
                        }
                      }}
                    >
                      Type the Code…
                    </Button>
                  )}
                  <Button
                    disabled={busy}
                    onClick={() => {
                      run(carryNow)
                    }}
                  >
                    Sync Now
                  </Button>
                  <Button
                    disabled={busy}
                    onClick={() => {
                      setOpen({ sheet: 'turnOff' })
                    }}
                  >
                    Turn Off…
                  </Button>
                </div>
              </Field>

              <Field
                label="Recovery code"
                hint="Another computer needs it to use these settings. Nobody can look it up for you."
              >
                <div className={styles.row}>
                  <Button
                    disabled={busy}
                    onClick={() => {
                      run(async () => {
                        const code = await carryCode()
                        if (code === null) {
                          setError('Windows no longer has the code. Make a new one, or type it in.')
                          return
                        }
                        setOpen({ sheet: 'code', code, isNew: false })
                      })
                    }}
                  >
                    Show…
                  </Button>
                  <Button
                    disabled={busy}
                    onClick={() => {
                      setOpen({ sheet: 'newCode' })
                    }}
                  >
                    Make a New One…
                  </Button>
                </div>
              </Field>

              <Field label="Computers">
                <ul className={page.list}>
                  {status.computers.map((computer) => (
                    <li key={computer.id} className={page.item}>
                      <span className={page.name}>{computer.name}</span>
                      <span className={styles.name}>
                        {computer.isThisOne ? 'This PC' : platformName(computer.platform)}
                      </span>
                      {!computer.isThisOne && (
                        <Button
                          variant="plain"
                          aria-label={`Remove ${computer.name} from the list`}
                          disabled={busy}
                          onClick={() => {
                            run(() => carryForgetComputer(computer.id))
                          }}
                        >
                          Remove
                        </Button>
                      )}
                    </li>
                  ))}
                </ul>
              </Field>

              {status.accountsElsewhere.length > 0 && (
                <Field
                  label="Other accounts"
                  hint="Your other computers have these. Their settings are waiting here for them."
                >
                  <ul className={page.list}>
                    {status.accountsElsewhere.map((account) => (
                      <li key={account.address} className={page.item}>
                        <span className={page.name}>{account.address}</span>
                        <Button
                          aria-label={`Sign in to ${account.address}`}
                          onClick={() => {
                            setSignIn(account.address)
                          }}
                        >
                          Sign In…
                        </Button>
                        <Button
                          variant="plain"
                          aria-label={`Do not use ${account.address} on this PC`}
                          disabled={busy}
                          onClick={() => {
                            run(() => carryNotHere(account.address))
                          }}
                        >
                          Not on This PC
                        </Button>
                      </li>
                    ))}
                  </ul>
                </Field>
              )}
            </>
          )}
        </Form>

        {/* Always there, so that nothing moves when it has something to say. */}
        <p className={styles.status} role="status">
          {error ?? (busy ? 'Just a moment…' : '')}
        </p>
      </section>

      <section className={styles.section}>
        <h2 className={styles.heading}>Backup</h2>
        <Form>
          <Field
            label="Backup file"
            hint="The same settings as a file you keep yourself, locked with a password. It works without Sync."
          >
            <div className={styles.row}>
              <Button
                disabled={busy}
                onClick={() => {
                  setOpen({ sheet: 'save' })
                }}
              >
                Save…
              </Button>
              <Button
                disabled={busy}
                onClick={() => {
                  run(async () => {
                    const path = await carryBackupPick()
                    if (path !== null) setOpen({ sheet: 'restore', path })
                  })
                }}
              >
                Choose File…
              </Button>
            </div>
          </Field>
        </Form>
      </section>

      {open?.sheet === 'code' && <CodeSheet code={open.code} isNew={open.isNew} onClose={close} />}
      {open?.sheet === 'enter' && (
        <EnterSheet
          accountId={open.accountId}
          address={nameOf(open.accountId)}
          onClose={close}
          onEntered={() => {
            close()
            void refresh()
            toast.show({ title: 'Your settings are the same on all your computers now.' })
          }}
          onReplaced={(code) => {
            void refresh()
            setOpen({ sheet: 'code', code, isNew: true })
          }}
        />
      )}
      {open?.sheet === 'newCode' && (
        <ConfirmSheet
          title="Make a new recovery code?"
          description="Your other computers will ask for the new code. The old one opens nothing any more."
          confirm="Make a New Code"
          work={carryNewCode}
          onClose={close}
          onDone={(code) => {
            void refresh()
            setOpen({ sheet: 'code', code, isNew: true })
          }}
        />
      )}
      {open?.sheet === 'turnOff' && (
        <TurnOffSheet
          onClose={close}
          onDone={() => {
            close()
            void refresh()
          }}
        />
      )}
      {open?.sheet === 'save' && (
        <PasswordSheet
          title="Save a backup"
          description="Choose a password for the file. Without it, nobody can open the backup, and it cannot be looked up."
          confirm="Save…"
          isNew
          work={async (password) => {
            if (await carryBackupSave(password)) toast.show({ title: 'The backup was saved.' })
          }}
          onClose={close}
        />
      )}
      {open?.sheet === 'restore' && (
        <PasswordSheet
          title="Use a backup"
          description="Settings that differ will be as they are in the backup. What you have added since stays. If a Mac uses Auto-Delete, the senders it clears come back too."
          confirm="Use Backup"
          work={async (password) => {
            await carryBackupRestore(open.path, password)
            toast.show({ title: 'The settings from the backup are in place.' })
          }}
          onClose={close}
        />
      )}

      <AccountAssistant
        open={signIn !== null}
        email={signIn ?? undefined}
        onOpenChange={(next) => {
          if (!next) {
            setSignIn(null)
            void refresh()
          }
        }}
      />
    </>
  )
}

function platformName(platform: string): string {
  if (platform === 'mac') return 'Mac'
  if (platform === 'windows') return 'Windows'
  return platform
}

function whenSynced(at: number | null): string {
  if (at === null) return 'Not yet'
  return new Date(at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })
}

/* ---------------------------------------------------------------------- sheets */

function CodeSheet({
  code,
  isNew,
  onClose,
}: {
  code: string
  isNew: boolean
  onClose: () => void
}) {
  const [copied, setCopied] = useState(false)

  return (
    <Sheet
      open
      onOpenChange={(next) => {
        if (!next) onClose()
      }}
      title="Your recovery code"
      description={
        isNew
          ? 'Write it down and keep it somewhere safe. You type it in on your other computers, and it is the only way to open these settings.'
          : 'Type this in on your other computers to use the same settings there.'
      }
      footer={
        <>
          <Button
            onClick={() => {
              void navigator.clipboard.writeText(code).then(() => {
                setCopied(true)
              })
            }}
          >
            {copied ? 'Copied' : 'Copy'}
          </Button>
          <Button variant="filled" onClick={onClose}>
            {isNew ? 'I Have Written It Down' : 'Done'}
          </Button>
        </>
      }
    >
      <p className={page.code}>{code}</p>
    </Sheet>
  )
}

/** Runs a sheet's work, and keeps the sheet open with the reason when it fails. */
function useWork() {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const run = (work: () => Promise<void>) => {
    setBusy(true)
    setError(null)
    void work()
      .catch((cause: unknown) => {
        setError(reasonFor(cause))
      })
      .finally(() => {
        setBusy(false)
      })
  }

  return { busy, error, run }
}

function ConfirmSheet<T>({
  title,
  description,
  confirm,
  work,
  onClose,
  onDone,
}: {
  title: string
  description: string
  confirm: string
  work: () => Promise<T>
  onClose: () => void
  onDone: (result: T) => void
}) {
  const { busy, error, run } = useWork()

  return (
    <Sheet
      open
      onOpenChange={(next) => {
        if (!next && !busy) onClose()
      }}
      title={title}
      description={description}
      footer={
        <>
          <Button disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="filled"
            disabled={busy}
            onClick={() => {
              run(async () => {
                onDone(await work())
              })
            }}
          >
            {confirm}
          </Button>
        </>
      }
    >
      <p className={styles.status} role="status">
        {error ?? (busy ? 'Just a moment…' : '')}
      </p>
    </Sheet>
  )
}

function TurnOffSheet({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
  const { busy, error, run } = useWork()
  const [remove, setRemove] = useState(false)

  return (
    <Sheet
      open
      onOpenChange={(next) => {
        if (!next && !busy) onClose()
      }}
      title="Turn Sync off?"
      description="Your settings stay as they are on this PC. They are no longer kept the same as on your other computers."
      footer={
        <>
          <Button disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant={remove ? 'destructive' : 'filled'}
            disabled={busy}
            onClick={() => {
              run(async () => {
                await carryTurnOff(remove)
                onDone()
              })
            }}
          >
            Turn Off
          </Button>
        </>
      }
    >
      <label className={styles.choice}>
        <input
          type="checkbox"
          className={styles.checkbox}
          checked={remove}
          disabled={busy}
          onChange={(event) => {
            setRemove(event.target.checked)
          }}
        />
        Also remove the copy in the mailbox
      </label>
      <p className={styles.hint}>
        {remove
          ? 'Your other computers will have nothing to sync with until one of them puts it back.'
          : 'Your other computers go on using it.'}
      </p>
      <p className={styles.status} role="status">
        {error ?? (busy ? 'Just a moment…' : '')}
      </p>
    </Sheet>
  )
}

function PasswordSheet({
  title,
  description,
  confirm,
  isNew = false,
  work,
  onClose,
}: {
  title: string
  description: string
  confirm: string
  isNew?: boolean
  work: (password: string) => Promise<void>
  onClose: () => void
}) {
  const { busy, error, run } = useWork()
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')

  // Eight characters, as the format has it. The core refuses a shorter one too.
  const ready = isNew ? Array.from(password).length >= 8 && password === again : password !== ''

  const submit = () => {
    if (!ready || busy) return
    run(async () => {
      await work(password)
      onClose()
    })
  }

  return (
    <Sheet
      open
      onOpenChange={(next) => {
        if (!next && !busy) onClose()
      }}
      title={title}
      description={description}
      footer={
        <>
          <Button disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button variant="filled" disabled={!ready || busy} onClick={submit}>
            {confirm}
          </Button>
        </>
      }
    >
      <form
        className={page.fields}
        onSubmit={(event) => {
          event.preventDefault()
          submit()
        }}
      >
        <TextField
          label="Password"
          type="password"
          autoComplete="off"
          autoFocus
          value={password}
          onChange={(event) => {
            setPassword(event.target.value)
          }}
        />
        {isNew && (
          <TextField
            label="Password again"
            type="password"
            autoComplete="off"
            value={again}
            onChange={(event) => {
              setAgain(event.target.value)
            }}
          />
        )}
        {/* Enter submits a form with two fields only when it has a submit button. */}
        <button type="submit" hidden />
      </form>
      <p className={styles.status} role="status">
        {error ??
          (busy ? 'Just a moment…' : isNew && !ready ? 'At least 8 characters, typed twice.' : '')}
      </p>
    </Sheet>
  )
}

function EnterSheet({
  accountId,
  address,
  onClose,
  onEntered,
  onReplaced,
}: {
  accountId: number
  address: string
  onClose: () => void
  onEntered: () => void
  onReplaced: (code: string) => void
}) {
  const { busy, error, run } = useWork()
  const [step, setStep] = useState<'code' | 'differences' | 'replace'>('code')
  const [code, setCode] = useState('')
  const [differences, setDifferences] = useState<DifferenceInWords[]>([])
  const [side, setSide] = useState<SyncSide>('theirs')

  const enter = async (chosen: SyncSide) => {
    await carryEnter(accountId, code, chosen)
    onEntered()
  }

  const next = () => {
    if (busy || code.trim() === '') return
    run(async () => {
      const found = await carryPeek(accountId, code)
      if (found.length === 0) {
        await enter('theirs')
        return
      }
      setDifferences(found.map(inWords))
      setStep('differences')
    })
  }

  const status = (
    <p className={styles.status} role="status">
      {error ?? (busy ? 'Just a moment…' : '')}
    </p>
  )
  const change = (open: boolean) => {
    if (!open && !busy) onClose()
  }

  if (step === 'replace') {
    return (
      <Sheet
        open
        onOpenChange={change}
        title="Replace the settings that are there?"
        description={`The settings another computer keeps in ${address} are deleted there, and the ones on this PC take their place under a new code. Your other computers keep their own settings and will ask for the new code.`}
        footer={
          <>
            <Button
              disabled={busy}
              onClick={() => {
                setStep('code')
              }}
            >
              Back
            </Button>
            <Button
              variant="destructive"
              disabled={busy}
              onClick={() => {
                run(async () => {
                  onReplaced(await carryTurnOn(accountId, true))
                })
              }}
            >
              Replace
            </Button>
          </>
        }
      >
        {status}
      </Sheet>
    )
  }

  if (step === 'differences') {
    return (
      <Sheet
        open
        onOpenChange={change}
        title="Some settings are not the same"
        description="Both this PC and your other computers have set these. Which should count? Everything only one side has is kept."
        footer={
          <>
            <Button disabled={busy} onClick={onClose}>
              Cancel
            </Button>
            <Button
              variant="filled"
              disabled={busy}
              onClick={() => {
                run(() => enter(side))
              }}
            >
              Continue
            </Button>
          </>
        }
      >
        <div className={page.scroll} tabIndex={0} role="group" aria-label="What is different">
          <table className={page.table}>
            <thead>
              <tr>
                <th scope="col">Setting</th>
                <th scope="col">Other computers</th>
                <th scope="col">This PC</th>
              </tr>
            </thead>
            <tbody>
              {differences.map((difference) => (
                <tr key={difference.key}>
                  <th scope="row">{difference.what}</th>
                  <td>{difference.theirs}</td>
                  <td>{difference.ours}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <div role="radiogroup" aria-label="Which settings count" className={page.fields}>
          {(
            [
              ['theirs', 'Use the settings from my other computers (suggested)'],
              ['ours', 'Use the settings from this PC'],
            ] as const
          ).map(([value, label]) => (
            <label key={value} className={styles.choice}>
              <input
                type="radio"
                name="sync-side"
                className={styles.radio}
                checked={side === value}
                disabled={busy}
                onChange={() => {
                  setSide(value)
                }}
              />
              {label}
            </label>
          ))}
        </div>
        {status}
      </Sheet>
    )
  }

  return (
    <Sheet
      open
      onOpenChange={change}
      title="Type the recovery code"
      description={`Another computer keeps its settings in ${address}. Its code is in Halcyon there, in Settings under Sync.`}
      footer={
        <>
          <Button disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button variant="filled" disabled={busy || code.trim() === ''} onClick={next}>
            Continue
          </Button>
        </>
      }
    >
      <form
        className={page.fields}
        onSubmit={(event) => {
          event.preventDefault()
          next()
        }}
      >
        <TextField
          label="Recovery code"
          autoComplete="off"
          autoFocus
          spellCheck={false}
          placeholder="XXXX-XXXX-XXXX-XXXX-XXXX-XXXX"
          value={code}
          onChange={(event) => {
            setCode(event.target.value)
          }}
        />
        <div>
          <Button
            variant="plain"
            disabled={busy}
            onClick={() => {
              setStep('replace')
            }}
          >
            I No Longer Have the Code…
          </Button>
        </div>
      </form>
      {status}
    </Sheet>
  )
}
