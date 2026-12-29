import { useEffect, useState } from 'react'

import { useAccounts } from '@/app/queries'
import { autoDeleteFromSenders, autoDeleteOffer, autoDeleteStatus } from '@/lib/autodelete'
import type { AutoDeleteOffer } from '@/lib/generated/AutoDeleteOffer'
import type { AutoDeleteStatus } from '@/lib/generated/AutoDeleteStatus'
import { othersInWords } from '@/features/settings/autoDeleteWords'
import { reasonFor, settingsOpen } from '@/lib/ipc'
import { Button, Sheet, useToast } from '@/ui'
import styles from '@/features/settings/settings.module.css'

/**
 * "Auto-Delete from Sender…" in the message menu.
 *
 * It lists the sender and switches Auto-Delete on, so it says which others that affects: a list
 * may have come along from another computer long before anybody switched it on here.
 */
export interface AutoDeleteSheetProps {
  /** The messages whose senders are meant. The sheet is open while this is not empty. */
  messageIds: number[]
  onClose: () => void
}

export function AutoDeleteSheet({ messageIds, onClose }: AutoDeleteSheetProps) {
  const toast = useToast()
  const { data: accounts = [] } = useAccounts()
  const [offers, setOffers] = useState<AutoDeleteOffer[] | null>(null)
  const [statuses, setStatuses] = useState<AutoDeleteStatus[]>([])
  const [everybody, setEverybody] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const asked = messageIds.join()
  useEffect(() => {
    const here = { gone: false }
    setOffers(null)
    setEverybody(false)
    setError(null)
    if (asked === '') return

    void (async () => {
      const found = await autoDeleteOffer(asked.split(',').map(Number))
      const ids = [...new Set(found.map((offer) => offer.accountId))]
      const known = await Promise.all(ids.map(autoDeleteStatus))
      if (here.gone) return
      setOffers(found)
      setStatuses(known.filter((status) => status !== null))
    })().catch((cause: unknown) => {
      if (here.gone) return
      setOffers([])
      setError(reasonFor(cause))
    })

    return () => {
      here.gone = true
    }
  }, [asked])

  if (messageIds.length === 0 || offers === null) return null

  const fresh = offers.filter((offer) => !offer.isListed)
  const only = fresh.length === 1 ? fresh[0] : undefined

  const add = () => {
    const pattern = (offer: AutoDeleteOffer) =>
      everybody && offer.domain !== null ? offer.domain : offer.address
    setBusy(true)
    setError(null)
    void (async () => {
      for (const accountId of new Set(fresh.map((offer) => offer.accountId))) {
        await autoDeleteFromSenders(
          accountId,
          fresh.filter((offer) => offer.accountId === accountId).map(pattern),
        )
      }
      toast.show({
        title: 'Auto-Delete is on',
        description: 'Their mail goes to the Bin at the next run. Settings has the times.',
      })
      onClose()
    })()
      .catch((cause: unknown) => {
        setError(reasonFor(cause))
      })
      .finally(() => {
        setBusy(false)
      })
  }

  const openSettings = () => {
    void settingsOpen('autodelete')
    onClose()
  }

  if (fresh.length === 0) {
    return (
      <Sheet
        open
        onOpenChange={(next) => {
          if (!next) onClose()
        }}
        title={offers.length === 0 ? 'There is no sender to add' : 'Already in your list'}
        description={
          offers.length === 0
            ? (error ?? 'These messages do not say who sent them.')
            : 'Auto-Delete has every one of these senders already.'
        }
        footer={
          <>
            <Button onClick={onClose}>Close</Button>
            <Button variant="filled" onClick={openSettings}>
              Auto-Delete Settings…
            </Button>
          </>
        }
      />
    )
  }

  const title =
    only !== undefined
      ? `Delete mail from ${only.address} automatically?`
      : `Delete mail from these ${String(fresh.length)} senders automatically?`

  return (
    <Sheet
      open
      onOpenChange={(next) => {
        if (!next && !busy) onClose()
      }}
      title={title}
      description="Their new mail goes to the Bin by itself. It is never erased, and mail you flag stays."
      footer={
        <>
          <Button disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button variant="filled" disabled={busy} onClick={add}>
            {only !== undefined ? 'Add Sender' : 'Add These Senders'}
          </Button>
        </>
      }
    >
      {/* In the sheet and not among its buttons: a domain can be any length. */}
      {only?.domain != null && (
        <div role="radiogroup" aria-label="Whose mail" className={styles.section}>
          {[
            { value: false, label: 'This address only' },
            { value: true, label: `Everybody at ${only.domain}` },
          ].map(({ value, label }) => (
            <label key={label} className={styles.choice}>
              <input
                type="radio"
                name="auto-delete-whose"
                className={styles.radio}
                checked={everybody === value}
                disabled={busy}
                onChange={() => {
                  setEverybody(value)
                }}
              />
              {label}
            </label>
          ))}
        </div>
      )}
      {only === undefined && (
        <ul>
          {fresh.map((offer) => (
            <li key={`${String(offer.accountId)} ${offer.address}`}>{offer.address}</li>
          ))}
        </ul>
      )}
      {statuses
        .filter((status) => !status.enabled && status.senders.length > 0)
        .map((status) => (
          <p key={status.accountId} className={styles.hint}>
            {othersInWords(
              status.senders.length,
              accounts.find((account) => account.id === status.accountId)?.email ?? 'this account',
            )}
          </p>
        ))}
      <p className={styles.status} role="status">
        {error ?? ''}
      </p>
    </Sheet>
  )
}
