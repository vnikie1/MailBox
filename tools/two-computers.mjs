/**
 * Plays one computer's part of a trial with two: opens Halcyon Test, closes it, kills it, freezes
 * it, takes its network away, by a table that the other computer plays its own part of.
 *
 *   node tools/two-computers.mjs stage   <address> [<address>…]     a new store with these accounts
 *   node tools/two-computers.mjs play    <table.json> <side> <log>  one side of a table
 *   node tools/two-computers.mjs serve   <address> <log>          the steps come from a mailbox
 *   node tools/two-computers.mjs clear                              takes everything of it away
 *
 * Made with tools/build-test-copy.ps1. The accounts are the made-up ones of test/dovecot, and the
 * mail server is reached through a relay in here, which can be cut without touching the network of
 * the computer. Nothing here knows Halcyon or Halcyon Dev, or can: the test copy has a name, a
 * store and passwords of its own, and only the process this started is ever stopped.
 *
 * ## The table
 *
 *   { "clock": { "r0": <ms>, "v0": <ms>, "k": 30 },
 *     "steps": [ { "at": <real seconds after r0>, "side": "pc", "do": "open" }, … ] }
 *
 * `open` takes `v0` and `r0` of its own where time is to jump while nobody is open, and `ahead`, in
 * milliseconds of the fast clock, for a computer whose clock is wrong.
 *
 * ## The log
 *
 *   shown | real | who | event | details
 */

import { spawn } from 'node:child_process'
import {
  appendFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  statSync,
  openSync,
  readSync,
  closeSync,
} from 'node:fs'
import net from 'node:net'
import path from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { fileURLToPath } from 'node:url'

import { connect, connectForGood } from './two-computers-imap.mjs'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const EXE = path.join(ROOT, 'src-tauri/target/test-copy/debug/halcyon-test.exe')
const DATA = path.join(process.env.LOCALAPPDATA, 'com.uniki.halcyon.test')
const STORE = path.join(DATA, 'halcyon.db')
const APP_LOG = path.join(DATA, 'diagnostics', 'halcyon.log')
const SERVICE = 'Halcyon Test'

const SERVER = { host: process.env.HALCYON_TEST_IMAP_HOST ?? '192.168.1.15', port: 9993 }
const RELAY = 19993
const DEBUG = 9444
const PASSWORD = 'halcyon-test-only'

const wait = (ms) => new Promise((done) => setTimeout(done, ms))

/* ------------------------------------------------------------------------------- Windows */

/** One PowerShell for as long as this runs: starting one takes longer than what it is to do. */
const shell = (() => {
  let child
  let waiting = []
  const start = () => {
    child = spawn('powershell.exe', ['-NoProfile', '-NoLogo', '-Command', '-'], {
      stdio: ['pipe', 'pipe', 'inherit'],
      windowsHide: true,
    })
    let text = ''
    child.stdout.on('data', (data) => {
      text += data
      for (;;) {
        const end = text.indexOf('#done\r\n')
        if (end < 0) return
        waiting.shift()?.(text.slice(0, end).trim())
        text = text.slice(end + 7)
      }
    })
    const code = `
      using System; using System.Runtime.InteropServices; using System.Text;
      public static class Win {
        [DllImport("ntdll.dll")] public static extern int NtSuspendProcess(IntPtr h);
        [DllImport("ntdll.dll")] public static extern int NtResumeProcess(IntPtr h);
        delegate bool Each(IntPtr h, IntPtr l);
        [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr l);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
        [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
        public static int Close(uint pid, string title) {
          int closed = 0;
          EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); var s = new StringBuilder(200); GetWindowText(h, s, 200);
            if (p == pid && s.ToString() == title) { PostMessageW(h, 0x10, IntPtr.Zero, IntPtr.Zero); closed++; } return true; }, IntPtr.Zero);
          return closed; }
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Cred { public int Flags; public int Type; public string Target; public string Comment; public long Written; public int Size; public IntPtr Blob; public int Persist; public int Count; public IntPtr Attributes; public string Alias; public string User; }
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CredWriteW(ref Cred c, int f);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern bool CredDeleteW(string t, int type, int f);
        public static bool Keep(string target, string user, string secret) {
          byte[] b = Encoding.Unicode.GetBytes(secret); IntPtr p = Marshal.AllocHGlobal(b.Length); Marshal.Copy(b, 0, p, b.Length);
          Cred c = new Cred { Type = 1, Target = target, User = user, Size = b.Length, Blob = p, Persist = 2 };
          bool ok = CredWriteW(ref c, 0); Marshal.FreeHGlobal(p); return ok; }
      }`
    void run(
      `Add-Type -TypeDefinition ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('${Buffer.from(code).toString('base64')}')))`,
    )
  }
  const run = (command) =>
    new Promise((done) => {
      waiting.push(done)
      child.stdin.write(`${command}; '#done'\n`)
    })
  return {
    run: (command) => {
      if (child === undefined) start()
      return run(command)
    },
    end: () => child?.stdin.end(),
  }
})()

const quoted = (text) => `'${text.replaceAll("'", "''")}'`
const entry = (user) => `${user}.${SERVICE}`

/* --------------------------------------------------------------------------------- relay */

/** Everything between the app and the server goes through here. */
function relay() {
  const open = new Set()
  let lag = 0

  const server = net.createServer((app) => {
    const imap = net.connect(SERVER)
    const pair = [app, imap]
    open.add(pair)
    const end = () => {
      open.delete(pair)
      app.destroy()
      imap.destroy()
    }
    app.on('data', (data) => imap.write(data))
    imap.on('data', (data) => {
      if (lag === 0) app.write(data)
      else setTimeout(() => app.destroyed || app.write(data), lag)
    })
    for (const socket of pair) {
      socket.on('error', end)
      socket.on('close', end)
    }
  })
  const listen = () => server.listen(RELAY, '127.0.0.1')
  listen()
  const hangUp = () => {
    for (const [app, imap] of open) {
      app.destroy()
      imap.destroy()
    }
  }

  return {
    /** Nobody answers, as without a network: whoever tries is turned away at once. */
    cut: () => {
      server.close()
      hangUp()
    },
    /** Drops what is open, and takes new connections: an answer on its way is lost. */
    drop: hangUp,
    mend: () => {
      if (!server.listening) listen()
    },
    slow: (ms) => {
      lag = ms
    },
    end: () => {
      if (server.listening) server.close()
      hangUp()
    },
  }
}

/* ------------------------------------------------------------------------------- the app */

const app = {
  child: null,
  isOver: false,
  clock: null,
  family: '',

  shown() {
    const { r0, v0, k } = this.clock
    return v0 + (Date.now() - r0) * k
  },

  start(clock, log = 'halcyon_lib=debug,html5ever=error,warn') {
    if (this.child !== null) throw new Error('it is open already')
    this.clock = clock
    this.child = spawn(EXE, [], {
      stdio: 'ignore',
      env: {
        ...process.env,
        HALCYON_CLOCK: `${clock.r0},${clock.v0},${clock.k}`,
        HALCYON_LOG: log,
        // Without the graphics card, or RivaTuner puts itself into the page and takes it down now
        // and then: once in a few starts on the PC this was written on.
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${DEBUG} --disable-background-timer-throttling --disable-renderer-backgrounding --disable-gpu --disable-gpu-compositing`,
      },
    })
    const { child } = this
    child.once('exit', () => {
      if (this.child === child) this.child = null
    })
    return child.pid
  },

  async ended(ms) {
    const until = Date.now() + ms
    while (this.child !== null && Date.now() < until) await wait(50)
    return this.child === null
  },

  /** As the user closes it: its window is asked to. */
  async quit() {
    if (this.child === null) return true
    const closed = await shell.run(`[Win]::Close(${this.child.pid}, 'Halcyon Test')`)
    if (closed !== '1') throw new Error(`it has ${closed} windows to close`)
    return this.ended(10_000)
  },

  async kill() {
    this.child?.kill('SIGKILL')
    return this.ended(5_000)
  },

  /** With the processes of its page, or those give up on it while it does not answer. */
  async freeze() {
    this.family = await shell.run(
      `$all = Get-CimInstance Win32_Process; $ids = @(${this.child.pid}); do { $n = $ids.Count; $ids = @($ids) + @($all | Where-Object { $ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId } | ForEach-Object { [int]$_.ProcessId }) } while ($ids.Count -gt $n); foreach ($id in $ids) { [Win]::NtSuspendProcess((Get-Process -Id $id).Handle) | Out-Null }; $ids -join ','`,
    )
    return `${this.family.split(',').length} processes`
  },

  /** Once, and only what was frozen: later the numbers may be other programs'. */
  async thaw() {
    const { family } = this
    this.family = ''
    if (family === '') return
    await shell.run(
      `foreach ($id in @(${family})) { [Win]::NtResumeProcess((Get-Process -Id $id).Handle) | Out-Null }`,
    )
  },

  /** Runs something in its page, where the commands of the app can be called. */
  async ask(expression) {
    const until = Date.now() + 10_000
    for (;;) {
      let why = new Error('its page did not come')
      try {
        const pages = await (await fetch(`http://127.0.0.1:${DEBUG}/json`)).json()
        const page = pages.find((one) => one.type === 'page' && !one.url.includes('settings=1'))
        if (page !== undefined) return await evaluate(page.webSocketDebuggerUrl, expression)
      } catch (error) {
        // Not there yet, or there and not ready: the app has not put its commands in.
        if (error.isAnswer && !/undefined \(reading 'invoke'\)/.test(error.message)) throw error
        why = error
      }
      if (this.child === null) throw new Error('the app is not open')
      if (Date.now() > until) {
        throw new Error(
          why.message === 'fetch failed'
            ? 'the page is gone (RivaTuner): repeat the case'
            : why.message,
        )
      }
      await wait(100)
    }
  },

  /** One of the app's own commands. What it is refused with is an object with a sentence in it. */
  async invoke(command, args = {}) {
    const { done, why } = await this.ask(
      `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})
        .then((done) => ({ done }), (why) => ({ why: why?.message ?? String(why) }))`,
    )
    if (why !== undefined) throw new Error(why)
    return done
  },
}

async function evaluate(url, expression) {
  const socket = new WebSocket(url)
  await new Promise((done, failed) => {
    socket.onopen = done
    socket.onerror = () => failed(new Error('no answer from its page'))
  })
  try {
    const answer = await new Promise((done, failed) => {
      socket.onmessage = (event) => done(JSON.parse(event.data))
      socket.onclose = () => failed(new Error('it closed'))
      socket.send(
        JSON.stringify({
          id: 1,
          method: 'Runtime.evaluate',
          params: { expression, awaitPromise: true, returnByValue: true },
        }),
      )
    })
    const { result, exceptionDetails } = answer.result
    if (exceptionDetails !== undefined) {
      const value = exceptionDetails.exception?.value ?? exceptionDetails.exception?.description
      const error = new Error(typeof value === 'object' ? JSON.stringify(value) : String(value))
      error.isAnswer = true
      throw error
    }
    return result.value
  } finally {
    socket.close()
  }
}

/* -------------------------------------------------------------------------- a new store */

/** What the test copy leaves behind when it goes wrong, which the next `fresh` would take away. */
function keepTraces() {
  const kept = path.join(ROOT, 'src-tauri/target/test-copy/traces', String(Date.now()))
  const crashes = path.join(DATA, 'EBWebView', 'Crashpad', 'reports')
  for (const [from, name] of [
    [APP_LOG, 'halcyon.log'],
    [crashes, 'crashes'],
  ]) {
    if (existsSync(from)) cpSync(from, path.join(kept, name), { recursive: true })
  }
}

async function clear() {
  keepTraces()
  rmSync(DATA, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 })
  rmSync(path.join(process.env.APPDATA, 'com.uniki.halcyon.test'), { recursive: true, force: true })
  const list = await shell.run('cmdkey /list')
  for (const [, target] of list.matchAll(/target=(.+)\r?\n/g)) {
    if (target.trim().endsWith(`.${SERVICE}`)) {
      await shell.run(`[Win]::CredDeleteW(${quoted(target.trim())}, 1, 0) | Out-Null`)
    }
  }
}

/** As new: nothing but what the app makes for itself when it is opened for the first time. */
async function fresh() {
  if (app.child !== null) await app.kill()
  await clear()
  const now = Date.now()
  app.start({ r0: now, v0: now, k: 1 })
  await app.ask('1')
  while (!existsSync(STORE)) await wait(100)
  await wait(1_000)
  if (!(await app.quit())) throw new Error('it did not close')
}

function inStore(work) {
  const store = new DatabaseSync(STORE)
  try {
    store.exec('PRAGMA busy_timeout = 5000')
    return work(store)
  } finally {
    store.close()
  }
}

/** Straight into the store. The way through the app tries SMTP as well, which the server has not. */
async function addAccount(address) {
  const user = `halcyon:${address}:password`
  await shell.run(`[Win]::Keep(${quoted(entry(user))}, ${quoted(user)}, ${quoted(PASSWORD)})`)
  inStore((store) => {
    const { lastInsertRowid: id } = store
      .prepare(
        `INSERT INTO account (display_name, email, provider, imap_host, imap_port, imap_security,
                              smtp_host, smtp_port, smtp_security, auth_kind, cred_ref, sort_order)
         VALUES (?, ?, 'other', '127.0.0.1', ?, 'tls', '127.0.0.1', 9587, 'starttls', 'password', ?,
                 (SELECT COUNT(*) FROM account))`,
      )
      .run(address, address, RELAY, `halcyon:${address}`)
    // Hundreds of made-up messages, on the screen of whoever uses this computer.
    store
      .prepare("INSERT OR REPLACE INTO setting (key, value) VALUES (?, '0')")
      .run(`notify.${id}.enabled`)
  })
  if (app.child !== null) {
    await app.invoke('sync_watch')
    await app.invoke('sync_all')
  }
}

async function stage(addresses) {
  await fresh()
  for (const address of addresses) await addAccount(address)
}

/* ------------------------------------------------------------------------------ the table */

const time = (ms) => {
  const date = new Date(ms)
  const two = (value) => String(value).padStart(2, '0')
  return `${two(date.getMonth() + 1)}-${two(date.getDate())} ${two(date.getHours())}:${two(date.getMinutes())}:${two(date.getSeconds())}`
}

function writer(file, who) {
  return (event, details = '', at = Date.now()) => {
    const { r0, v0, k } = app.clock
    const line = `${time(v0 + (at - r0) * k)} | ${time(at)} | ${who} | ${event} | ${details}`
    appendFileSync(file, `${line}\n`)
    console.log(line)
  }
}

/** What its own log says that matters here, as it is written. */
function follow(say) {
  let at = existsSync(APP_LOG) ? statSync(APP_LOG).size : 0
  let rest = ''
  const known = [
    [
      /auto-delete: ran .*account_id=(\d+) moved=(\d+) refused=(\d+)/,
      'ran',
      (m) => `account ${m[1]} moved ${m[2]} refused ${m[3]}`,
    ],
    [/auto-delete: taking over.*account_id=(\d+)/, 'takes over', (m) => `account ${m[1]}`],
    [/auto-delete: due.*account_id=(\d+) turn=(\w+)/, 'due', (m) => `account ${m[1]} ${m[2]}`],
    [/auto-delete: (?!ran|taking|due)(.*)/, 'trouble', (m) => m[1]],
    [/settings synchronised.*wrote=(\w+)/, 'exchange', (m) => (m[1] === 'true' ? 'wrote' : 'read')],
    [/the settings were not synchronised.*error=(.*)/, 'no exchange', (m) => m[1]],
  ]

  const timer = setInterval(() => {
    if (!existsSync(APP_LOG)) return
    const { size } = statSync(APP_LOG)
    if (size < at) at = 0
    if (size === at) return
    const buffer = Buffer.alloc(size - at)
    const file = openSync(APP_LOG, 'r')
    readSync(file, buffer, 0, buffer.length, at)
    closeSync(file)
    at = size
    const lines = (rest + buffer.toString('utf8')).split('\n')
    rest = lines.pop()
    for (const line of lines) {
      const real = Date.parse(line.slice(0, 27))
      for (const [pattern, event, words] of known) {
        const match = pattern.exec(line)
        if (match !== null) {
          say(event, words(match), Number.isNaN(real) ? Date.now() : real)
          break
        }
      }
    }
  }, 200)
  return () => clearInterval(timer)
}

/** What a step does. Each returns what to write down about it. */
function actions(table, wire) {
  const account = (step) => step.account ?? 1
  return {
    open: (step) => {
      const clock = { ...table.clock, ...(step.clock ?? {}) }
      return `process ${app.start({ ...clock, v0: clock.v0 + (step.ahead ?? 0) })}`
    },
    quit: async () => ((await app.quit()) ? '' : 'DID NOT CLOSE'),
    kill: async () => ((await app.kill()) ? '' : 'STILL THERE'),
    freeze: () => app.freeze(),
    thaw: () => app.thaw(),
    cut: () => wire.cut(),
    drop: () => wire.drop(),
    mend: () => wire.mend(),
    slow: (step) => wire.slow(step.ms),
    on: (step) => app.invoke('autodelete_set_enabled', { accountId: account(step), enabled: true }),
    off: (step) =>
      app.invoke('autodelete_set_enabled', { accountId: account(step), enabled: false }),
    times: (step) =>
      app.invoke('autodelete_set_times', { accountId: account(step), times: step.times }),
    list: async (step) =>
      JSON.stringify(
        await app.invoke('autodelete_add_list', { accountId: account(step), text: step.text }),
      ),
    unlist: (step) =>
      app.invoke('autodelete_remove', { accountId: account(step), pattern: step.pattern }),
    run: async (step) =>
      `moved ${await app.invoke('autodelete_run', { accountId: account(step) })}`,
    join: (step) =>
      app.invoke('carry_enter', { accountId: account(step), code: step.code, side: 'theirs' }),
    code: () => app.invoke('carry_new_code'),
    leave: (step) => app.invoke('carry_turn_off', { remove: step.remove === true }),
    exchange: () => app.invoke('carry_now'),
    /** A reminder, so many hours of the fast clock from now. */
    remind: async (step) => {
      const id = inStore((store) =>
        store.prepare('SELECT id FROM message WHERE subject = ? AND uid > 0').get(step.subject),
      )?.id
      if (id === undefined) return `NO MESSAGE ${step.subject}`
      const until = Math.floor(app.shown() / 1_000) + Math.round(step.hours * 3_600)
      await app.invoke('snooze', { request: { ids: [id], until } })
      return step.subject
    },
    status: async (step) => {
      const status = await app.invoke('autodelete_status', { accountId: account(step) })
      const holder = status.helpers.find((helper) => helper.hasTheJob)?.name
      return [
        `on ${status.enabled}`,
        `senders ${status.senders.length}`,
        `last ${status.lastRun === null ? '-' : time(status.lastRun)} by ${status.lastRunBy ?? 'this one'}`,
        `next ${status.nextRun === null ? '-' : time(status.nextRun)}`,
        `job ${holder ?? 'here or nobody'}`,
        `waits ${status.waitsForSync}`,
        `trouble ${status.trouble ?? '-'}`,
      ].join(', ')
    },
    /** What is where by what this computer has, to be held against the server. */
    store: (step) =>
      inStore((store) =>
        JSON.stringify(
          Object.fromEntries(
            store
              .prepare(
                `SELECT mailbox.remote_path AS path, json_group_array(message.subject) AS subjects
                   FROM message JOIN mailbox ON mailbox.id = message.mailbox_id
                  WHERE message.account_id = ? GROUP BY path ORDER BY path`,
              )
              .all(account(step))
              .map(({ path: name, subjects }) => [name, JSON.parse(subjects).sort()]),
          ),
        ),
      ),
    note: (step) => step.text,
  }
}

async function play(file, side, logFile) {
  const table = JSON.parse(readFileSync(file, 'utf8'))
  mkdirSync(path.dirname(path.resolve(logFile)), { recursive: true })
  app.clock = table.clock

  const say = writer(logFile, side.toUpperCase())
  const stop = follow(say)
  const wire = relay()
  const can = actions(table, wire)
  const steps = table.steps.filter((step) => step.side === side).sort((a, b) => a.at - b.at)

  for (const step of steps) {
    const due = table.clock.r0 + step.at * 1_000
    if (due > Date.now()) await wait(due - Date.now())
    const words = step.case === undefined ? '' : `case ${step.case} `
    try {
      const done = await can[step.do](step)
      say(step.do, `${words}${done ?? ''}`)
    } catch (error) {
      say(step.do, `${words}FAILED ${error.message}`)
    }
  }

  await wait(1_000)
  if (app.child !== null) say('quit', `at the end ${await app.quit()}`)
  await wait(500)
  stop()
  wire.end()
}

/* -------------------------------------------------------------------- steps from elsewhere */

/**
 * Takes its steps from the other computer's bench, through two mailboxes on the test server: one
 * message for each step in "Steps", one for each answer in "Answers", a line of JSON as the subject.
 *
 * What may be asked for is what is in `verbs`, of Halcyon Test, with accounts of the test server.
 */
async function serve(address, logFile) {
  mkdirSync(path.dirname(path.resolve(logFile)), { recursive: true })
  const wire = relay()
  const write = writer(logFile, 'PC')
  const say = (event, details) => {
    if (app.clock !== null) write(event, details)
    else console.log(event, details)
  }

  let goneAt = 0
  const onGone = (error) => {
    if (Date.now() - goneAt > 30_000) say('line', `gone, opening it again: ${error.message}`)
    goneAt = Date.now()
  }
  const steps = await connectForGood(SERVER, address, PASSWORD, onGone)
  const answers = await connectForGood(SERVER, address, PASSWORD, onGone)
  for (const mailbox of ['Steps', 'Answers']) {
    await steps.command(`CREATE ${mailbox}`).catch(() => undefined)
    await steps.empty(mailbox)
  }

  const send = async (content) => {
    const line = JSON.stringify(content).replace(
      /[^\x20-\x7e]/g,
      (character) => `\\u${character.charCodeAt(0).toString(16).padStart(4, '0')}`,
    )
    await answers.append('Answers', `Subject: ${line}\r\n\r\n`)
  }

  const madeUp = (email) => {
    if (!/^[a-z0-9]+@halcyon\.test$/.test(email)) throw new Error('no account of the test server')
    return email
  }
  const number = (value) => {
    if (!Number.isFinite(value)) throw new Error('no number')
    return value
  }
  const idOf = (email) => {
    const id = inStore((store) =>
      store.prepare('SELECT id FROM account WHERE email = ?').get(madeUp(email)),
    )?.id
    if (id === undefined) throw new Error('that account is not here')
    return id
  }
  const kept = () =>
    inStore((store) =>
      Number(store.prepare("SELECT value FROM setting WHERE key = 'carry.account'").get()?.value),
    )
  const list = async (accountId, sender) => {
    const pattern = sender.replace(/!$/, '')
    await app.invoke('autodelete_add', { accountId, text: pattern, sure: true })
    await app.invoke('autodelete_ignore_kept', {
      accountId,
      pattern,
      ignoresKept: sender.endsWith('!'),
    })
  }

  let isExpected = true
  const open = async (step) => {
    const clock = { r0: number(step.r0), v0: number(step.v0), k: number(step.k) }
    for (let tries = 1; ; tries += 1) {
      isExpected = false
      app.start(clock)
      app.child.once('exit', () => {
        if (isExpected || app.isOver) return
        say('ended', 'by itself')
        void send({ event: 'ended' })
      })
      try {
        await app.ask('1')
        return
      } catch (error) {
        // RivaTuner, on the PC this was written on. Not what is being tried here.
        isExpected = true
        await app.kill()
        say('open', `its page did not come, try ${tries}: ${error.message}`)
        if (tries === 3) throw error
      }
    }
  }
  const close = async (how) => {
    isExpected = true
    if (!(await app[how]())) throw new Error('it is still there')
  }

  const verbs = {
    fresh: async () => {
      isExpected = true
      wire.mend()
      wire.slow(0)
      await fresh()
    },
    open,
    quit: () => close('quit'),
    kill: () => close('kill'),
    freeze: async () => void (await app.freeze()),
    thaw: () => app.thaw(),
    net: ({ how }) => {
      if (how === 'off') wire.cut()
      else if (how === 'fine') wire.mend()
      else if (how === 'lose') return loseTheNextMove(wire, say)
      else throw new Error('off, lose or fine')
    },
    account: ({ email }) => addAccount(madeUp(email)),
    join: ({ email, code }) =>
      app.invoke('carry_enter', { accountId: idOf(email), code: String(code), side: 'theirs' }),
    enter: ({ code }) =>
      app.invoke('carry_enter', { accountId: kept(), code: String(code), side: 'theirs' }),
    newcode: () => app.invoke('carry_new_code'),
    begin: ({ email }) => app.invoke('carry_turn_on', { accountId: idOf(email), replace: false }),
    unsync: () => app.invoke('carry_turn_off', { remove: false }),
    exchange: async () => {
      await app.invoke('carry_now').catch(() => undefined)
      return (await app.invoke('carry_status')).trouble?.message ?? 'ok'
    },
    on: ({ email }) =>
      app.invoke('autodelete_set_enabled', { accountId: idOf(email), enabled: true }),
    off: ({ email }) =>
      app.invoke('autodelete_set_enabled', { accountId: idOf(email), enabled: false }),
    rules: async ({ email, senders, kept: words, every, times, hours }) => {
      const accountId = idOf(email)
      const now = await app.invoke('autodelete_status', { accountId })
      for (const { pattern } of now.senders) {
        await app.invoke('autodelete_remove', { accountId, pattern })
      }
      for (const word of now.keep) await app.invoke('autodelete_keep_remove', { accountId, word })
      for (const sender of senders) await list(accountId, String(sender))
      for (const word of words) await app.invoke('autodelete_keep_add', { accountId, word })
      await app.invoke('autodelete_set_times', {
        accountId,
        times: { hours: hours ?? null, times: times ?? [], every: every ?? null },
      })
    },
    list: ({ email, sender }) => list(idOf(email), String(sender)),
    unlist: ({ email, sender }) =>
      app.invoke('autodelete_remove', {
        accountId: idOf(email),
        pattern: String(sender).replace(/!$/, ''),
      }),
    run: ({ email }) => app.invoke('autodelete_run', { accountId: idOf(email) }),
    remind: async ({ email, subject, hours }) => {
      const id = inStore((store) =>
        store
          .prepare(
            `SELECT message.id FROM message JOIN mailbox ON mailbox.id = message.mailbox_id
              WHERE message.account_id = ? AND mailbox.role = 'inbox' AND message.subject = ?`,
          )
          .get(idOf(email), subject),
      )?.id
      if (id === undefined) throw new Error('that message is not in the Inbox here')
      const until = Math.floor(app.shown() / 1_000) + Math.round(number(hours) * 3_600)
      await app.invoke('snooze', { request: { ids: [id], until } })
    },
    look: async ({ email }) => {
      const accountId = idOf(email)
      const status = await app.invoke('autodelete_status', { accountId })
      const sync = await app.invoke('carry_status')
      const holder = status.helpers.find((helper) => helper.hasTheJob)
      return inStore((store) => {
        const subjects = (role) =>
          store
            .prepare(
              `SELECT message.subject AS subject FROM message
                 JOIN mailbox ON mailbox.id = message.mailbox_id
                WHERE message.account_id = ? AND mailbox.role = ? ORDER BY subject`,
            )
            .all(accountId, role)
            .map((row) => row.subject)
        const cleans = (id) => {
          const device = store
            .prepare('SELECT value_json AS value FROM carried WHERE key = ?')
            .get(`device/${id}`)
          return device?.value == null ? [] : (JSON.parse(device.value).cleans ?? [])
        }
        return {
          inbox: subjects('inbox'),
          bin: subjects('trash'),
          duty: status.waitsForSync
            ? 'waits for Sync'
            : holder === undefined
              ? 'here, or nobody else'
              : `${holder.name} has it`,
          sync: sync.trouble?.message ?? '',
          waiting: store
            .prepare('SELECT COUNT(*) AS count FROM pending_op WHERE account_id = ?')
            .get(accountId).count,
          computers: sync.computers.map(
            (computer) => `${computer.name} [${cleans(computer.id).join(', ')}]`,
          ),
        }
      })
    },
  }

  const stop = follow((event, details, at) => {
    if (app.clock !== null) write(event, details, at)
    const ran = /^account (\d+) moved (\d+)/.exec(details ?? '')
    if (event !== 'ran' || ran === null) return
    const row = inStore((store) =>
      store
        .prepare(
          `SELECT account.email AS email, autodelete.last_run_at AS at FROM autodelete
             JOIN account ON account.id = autodelete.account_id WHERE account.id = ?`,
        )
        .get(Number(ran[1])),
    )
    if (row === undefined) return
    void send({
      event: 'ran',
      email: row.email,
      at: Math.floor(row.at / 1_000),
      moved: Number(ran[2]),
    })
  })

  console.log('waiting for steps')
  await steps.select('Steps')
  let seen = 0
  for (;;) {
    const found = await steps.command(
      `UID FETCH ${seen + 1}:* (UID BODY.PEEK[HEADER.FIELDS (SUBJECT)])`,
    )
    const messages = [
      ...found.matchAll(/UID (\d+) BODY\[[^\]]*\] \{\d+\}\r\nSubject: ([^]*?)\r\n\r\n/gi),
    ]
      .map(([, uid, subject]) => ({ uid: Number(uid), subject }))
      .filter(({ uid }) => uid > seen)
      .sort((a, b) => a.uid - b.uid)

    for (const { uid, subject } of messages) {
      seen = uid
      let step = {}
      try {
        try {
          step = JSON.parse(subject.replace(/\r\n[ \t]/g, ''))
        } catch {
          step = JSON.parse(subject.replace(/\r\n[ \t]+/g, ' '))
        }
        if (step.do === 'end') {
          await send({ n: step.n, answer: 'ok' })
          stop()
          wire.end()
          steps.end()
          answers.end()
          return
        }
        if (!Object.hasOwn(verbs, step.do)) throw new Error(`there is no ${step.do}`)
        const answer = (await verbs[step.do](step)) ?? 'ok'
        say(step.do, typeof answer === 'object' ? '' : String(answer))
        const shown = app.clock === null ? undefined : Math.round(app.shown())
        await send({ n: step.n, answer, shown })
      } catch (error) {
        say(String(step.do), `FAILED ${error.message}`)
        await send({ n: step.n, error: error.message })
      }
    }
    await wait(200)
  }
}

/**
 * The answer to the next move does not arrive. What is said between the app and the server cannot be
 * read here, so the answers are held up a little, and the line is cut as soon as something has
 * come into a Bin.
 */
async function loseTheNextMove(wire, say) {
  const addresses = inStore((store) => store.prepare('SELECT email FROM account').all())
  const eyes = await Promise.all(addresses.map(({ email }) => connect(SERVER, email, PASSWORD)))
  const look = async (eye) => /UIDNEXT (\d+)/.exec(await eye.command('STATUS Trash (UIDNEXT)'))?.[1]
  const before = await Promise.all(eyes.map(look))
  wire.slow(300)

  void (async () => {
    for (;;) {
      const now = await Promise.all(eyes.map(look))
      if (now.some((next, index) => next !== before[index])) break
      await wait(20)
    }
    wire.drop()
    wire.slow(0)
    say('lost', 'the answer to a move')
    for (const eye of eyes) eye.end()
  })().catch((error) => {
    wire.slow(0)
    say('lost', `FAILED ${error.message}`)
  })
}

/* ---------------------------------------------------------------------------------------- */

const [, , what, ...rest] = process.argv
try {
  if (what === 'clear') await clear()
  else if (what === 'stage' && rest.length > 0) await stage(rest)
  else if (what === 'play' && rest.length === 3) await play(...rest)
  else if (what === 'serve' && rest.length === 2) await serve(...rest)
  else {
    console.error(
      'stage <address>… | play <table.json> <side> <log> | serve <address> <log> | clear',
    )
    process.exitCode = 2
  }
} finally {
  // Whatever ends this script takes the app along: that is not the app ending by itself.
  app.isOver = true
  if (app.child !== null) await app.kill()
  shell.end()
}
