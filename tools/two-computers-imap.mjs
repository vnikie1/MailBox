/** As much IMAP as tools/two-computers.mjs needs, for the made-up accounts of test/dovecot. */

import tls from 'node:tls'

/** How long the server may say nothing before the line counts as gone: Wi-Fi drops without a word. */
const SILENCE = 20_000

export async function connect({ host, port }, user, password) {
  // The certificate of the test server is trusted by Windows and not by Node.
  const socket = tls.connect({ host, port, rejectUnauthorized: false })
  let text = ''
  let wake = () => undefined
  let failure = null
  const gone = (error) => Object.assign(error, { isLine: true })
  socket.on('data', (data) => {
    text += data.toString('latin1')
    wake()
  })
  socket.on('error', (error) => {
    failure ??= gone(error)
    wake()
  })
  socket.on('close', () => {
    failure ??= gone(new Error('the server hung up'))
    wake()
  })

  let isAsked = false
  socket.setTimeout(SILENCE, () => {
    if (isAsked) socket.destroy(new Error('the server says nothing'))
  })

  const until = async (test) => {
    isAsked = true
    try {
      for (;;) {
        const match = test(text)
        if (match) return match
        if (failure !== null) throw failure
        await new Promise((done) => {
          wake = done
        })
      }
    } finally {
      isAsked = false
    }
  }

  // One command after the other, whoever asks.
  let last = Promise.resolve()
  let number = 0
  const once = async (line, literal) => {
    const tag = `a${++number}`
    text = ''
    socket.write(`${tag} ${line}\r\n`, 'latin1')
    if (literal !== undefined) {
      await until((all) => /(^|\r\n)\+/.test(all))
      text = ''
      socket.write(`${literal}\r\n`, 'latin1')
    }
    const end = await until((all) =>
      new RegExp(`(^|\\r\\n)${tag} (OK|NO|BAD)[^\\r]*\\r\\n`).exec(all),
    )
    if (end[2] !== 'OK') throw new Error(`${line.slice(0, 40)}: ${end[0].trim()}`)
    return text
  }
  const command = (line, literal) => {
    const mine = last.then(() => once(line, literal))
    last = mine.catch(() => undefined)
    return mine
  }

  await until((all) => all.includes('\r\n'))
  await command(`LOGIN ${user} ${password}`)

  return {
    command,
    append: (mailbox, message) =>
      command(`APPEND ${mailbox} {${String(Buffer.byteLength(message, 'latin1'))}}`, message),
    async empty(mailbox) {
      const selected = await command(`SELECT ${mailbox}`)
      if (/\* 0 EXISTS/.test(selected)) return
      await command('STORE 1:* +FLAGS.SILENT (\\Deleted)')
      await command('EXPUNGE')
    },
    end: () => {
      failure = new Error('ended')
      socket.destroy()
    },
  }
}

/**
 * The same, over a line that is opened again when it goes. What was being asked is then asked again,
 * so it may be done twice: for a step that is read or an answer that is given, no harm.
 */
export async function connectForGood(server, user, password, onGone = () => undefined) {
  let selected = ''
  const open = async () => {
    const one = await connect(server, user, password)
    if (selected !== '') await one.command(`SELECT ${selected}`)
    return one
  }
  let line = await open()
  const again = async (ask) => {
    const until = Date.now() + 10 * 60_000
    for (;;) {
      try {
        return await ask(line)
      } catch (error) {
        if (!error.isLine || Date.now() > until) throw error
        onGone(error)
        await new Promise((done) => setTimeout(done, 1_000))
        const next = await open().catch(() => null)
        if (next === null) continue
        line.end()
        line = next
      }
    }
  }
  // One after the other here too, or two would open the line again at once.
  let last = Promise.resolve()
  const inTurn = (ask) => {
    const mine = last.then(() => again(ask))
    last = mine.catch(() => undefined)
    return mine
  }
  return {
    command: (text) => inTurn((one) => one.command(text)),
    select: (mailbox) => {
      selected = mailbox
      return inTurn((one) => one.command(`SELECT ${mailbox}`))
    },
    append: (mailbox, message) => inTurn((one) => one.append(mailbox, message)),
    empty: (mailbox) => inTurn((one) => one.empty(mailbox)),
    end: () => line.end(),
  }
}
