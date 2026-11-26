import type { ReactNode } from 'react'

import type { GuidePicture } from '@/lib/generated/GuidePicture'

import styles from './GuidePictures.module.css'

/**
 * The provider's screens, drawn, with the one thing to press marked.
 *
 * These are what a guide shows beside each step, so that somebody who has never seen Google's
 * pages knows the one in front of them is the right one and where on it to look.
 *
 * **Drawn, not photographed.** A photograph of Google's sign-in shows somebody's account, and
 * of the page that issues an app password it shows a live password. A drawing shows neither. It
 * also follows the theme, stays sharp at every display scale, and can leave out everything on
 * the page except what the step is about: the words Google uses for the heading and for the
 * control, and grey bars where the rest of its text is.
 *
 * The words that are spelled out are Google's own, because recognising them is the point.
 *
 * **What each was drawn from.** The warning, the same page with Advanced open, and the consent
 * page are from frames of the recording made for Google's review on 2026-11-16: where things
 * are on the page as well as what they say. That is how the warning came to have no card, its
 * sign above the heading and a button in capitals, none of which the first drawings had. The
 * account chooser is not in that recording, where the browser was already signed in and went
 * straight to the warning, and it does not always appear, so the first picture marks the
 * address and not the account. The three account pages could not be opened to look at, since
 * Google asks for the password again first; they are drawn from its help pages: a page title,
 * a name box with a Create button, a dialog with sixteen letters.
 *
 * Every picture is `aria-hidden`: the sentence beside it is the instruction, and says the same
 * thing in words.
 */

const WIDTH = 456
const HEIGHT = 216

/** A browser window on one of the provider's pages. `host` is what the address bar reads. */
function Screen({ host, children }: { host: string; children: ReactNode }) {
  return (
    <svg
      className={styles.picture}
      viewBox={`0 0 ${String(WIDTH)} ${String(HEIGHT)}`}
      aria-hidden="true"
      focusable="false"
    >
      <rect className={styles.window} x="0.5" y="0.5" width="455" height="215" rx="10" />
      <path
        className={styles.chrome}
        d="M0.5 28V10.5a10 10 0 0 1 10-10h435a10 10 0 0 1 10 10V28z"
      />

      {/* The address, because it is how anyone tells Google's page from a copy of it. */}
      <rect className={styles.address} x="118" y="6.5" width="220" height="16" rx="8" />
      <text className={styles.host} x="228" y="18" fontSize="9.5" textAnchor="middle">
        {host}
      </text>

      {children}
    </svg>
  )
}

/** The panel some of the provider's pages put their content in. Not all of them do. */
function Card({ x = 78, width = 300 }: { x?: number; width?: number }) {
  return <rect className={styles.card} x={x} y="40" width={width} height="164" rx="10" />
}

/** A line of the provider's text that the step is not about. */
function Line({ x = 98, y, width }: { x?: number; y: number; width: number }) {
  return <rect className={styles.line} x={x} y={y} width={width} height="6" rx="3" />
}

/** The mark: a ring round the one thing to press, and a pointer on it. */
function Mark({
  x,
  y,
  width,
  height,
  pointer = true,
}: {
  x: number
  y: number
  width: number
  height: number
  /** Off for something to look at, not to press. */
  pointer?: boolean
}) {
  const radius = Math.min(height / 2, 12)

  return (
    <g>
      <rect className={styles.halo} x={x} y={y} width={width} height={height} rx={radius} />
      <rect
        className={styles.ring}
        x={x}
        y={y}
        width={width}
        height={height}
        rx={radius}
        strokeWidth="2"
      />
      {pointer && (
        <path
          className={styles.pointer}
          strokeWidth="1"
          strokeLinejoin="round"
          transform={`translate(${String(x + width - 12)} ${String(y + height - 9)})`}
          d="M0 0v15l4-3.5 2.6 5.7 2.4-1.1-2.5-5.5h5z"
        />
      )}
    </g>
  )
}

/** One of the provider's buttons. `quiet` for an outlined one, `square` for a cornered one. */
function Pill({
  x,
  y,
  width,
  label,
  quiet = false,
  square = false,
}: {
  x: number
  y: number
  width: number
  label: string
  quiet?: boolean
  square?: boolean
}) {
  return (
    <g>
      <rect
        className={quiet ? styles.pillQuiet : styles.pill}
        x={x}
        y={y}
        width={width}
        height="24"
        rx={square ? 3 : 12}
      />
      <text
        className={quiet ? styles.pillQuietText : styles.pillText}
        x={x + width / 2}
        y={y + 16}
        fontSize={square ? 9.5 : 10.5}
        textAnchor="middle"
      >
        {label}
      </text>
    </g>
  )
}

function Title({ x = 98, y = 66, children }: { x?: number; y?: number; children: string }) {
  return (
    <text className={styles.title} x={x} y={y} fontSize="13.5">
      {children}
    </text>
  )
}

/* ------------------------------------------------------------- the browser sign-in */

/**
 * Google's sign-in, as the browser first opens on it. The address is what is marked.
 *
 * What is on the page varies: a list of accounts to choose from, a box for a password, or
 * nothing at all for somebody already signed in, who lands on the warning. What does not vary
 * is whose page it is, and that is the thing worth looking at before typing a password.
 */
function GoogleAccount() {
  return (
    <Screen host="accounts.google.com">
      <Mark x={112} y={2.5} width={232} height={24} pointer={false} />

      <Card />
      <Title>Choose an account</Title>
      <text className={styles.muted} x="98" y="83" fontSize="10.5">
        to continue to Halcyon
      </text>

      {/* An account. Bars, not a name: nobody's address belongs in a picture. */}
      <circle className={styles.line} cx="114" cy="115" r="11" />
      <Line x={134} y={107} width={104} />
      <Line x={134} y={119} width={150} />

      <rect className={styles.rule} x="98" y="140" width="260" height="1" />
      <circle className={styles.outline} cx="114" cy="165" r="9" strokeWidth="1.2" />
      <text className={styles.muted} x="134" y="169" fontSize="11">
        Use another account
      </text>
    </Screen>
  )
}

/** The top of the warning page: Google's red sign, its heading, and the two lines under it. */
function WarningTop() {
  return (
    <>
      <path className={styles.danger} d="M110 36l13 22h-26z" />
      <rect className={styles.onDanger} x="109" y="43.5" width="2" height="7.5" rx="1" />
      <rect className={styles.onDanger} x="109" y="52.8" width="2" height="2.2" rx="1" />

      <text className={styles.heading} x="98" y="80" fontSize="14">
        Google hasn&rsquo;t verified this app
      </text>
      <Line y={92} width={260} />
      <Line y={104} width={204} />
    </>
  )
}

function GoogleWarning() {
  return (
    <Screen host="accounts.google.com">
      <WarningTop />

      {/* The way on is the small link. The button is the way back, and the easier to press. */}
      <text className={styles.link} x="98" y="151" fontSize="10.5">
        Advanced
      </text>
      <Mark x={88} y={134} width={70} height={27} />
      <Pill x={262} y={135} width={96} label="BACK TO SAFETY" square />
    </Screen>
  )
}

function GoogleAdvanced() {
  return (
    <Screen host="accounts.google.com">
      <WarningTop />

      <text className={styles.link} x="98" y="133" fontSize="10.5">
        Hide Advanced
      </text>
      <Pill x={262} y={117} width={96} label="BACK TO SAFETY" square />

      {/* "Continue only if you understand the risks and trust the developer." */}
      <Line y={154} width={258} />
      <text className={styles.link} x="98" y="187" fontSize="10.5">
        Go to Halcyon (unsafe)
      </text>
      <Mark x={88} y={170} width={136} height={27} />
    </Screen>
  )
}

/**
 * The consent page. Two columns: whose account on the left, what is asked for on the right,
 * with Google's own note that the app is unverified above it and the buttons at the foot.
 */
function GoogleConsent() {
  return (
    <Screen host="accounts.google.com">
      <Card x={40} width={376} />
      <text className={styles.muted} x="56" y="55" fontSize="8.5">
        Sign in with Google
      </text>
      <rect className={styles.rule} x="40.5" y="61" width="375" height="1" />

      <Title x={56} y={84}>
        Halcyon wants
      </Title>
      <Title x={56} y={100}>
        access to your
      </Title>
      <Title x={56} y={116}>
        Google Account
      </Title>
      <circle className={styles.line} cx="62" cy="134" r="6" />
      <Line x={74} y={131} width={96} />

      {/* Google's note that it has not verified the app, which the page repeats here. */}
      <rect className={styles.code} x="228" y="70" width="172" height="34" rx="5" />
      <Line x={238} y={80} width={150} />
      <Line x={238} y={91} width={118} />

      {/* What is being asked for, which is the line worth reading on the real page. */}
      <rect
        className={styles.outline}
        x="228"
        y="113"
        width="13"
        height="10"
        rx="2"
        strokeWidth="1.1"
      />
      <path className={styles.outline} strokeWidth="1.1" d="M228.5 114.5l6 4.6 6-4.6" />
      <text className={styles.text} x="248" y="120" fontSize="8.6">
        Read, compose, send and
      </text>
      <text className={styles.text} x="248" y="131" fontSize="8.6">
        permanently delete all your
      </text>
      <text className={styles.text} x="248" y="142" fontSize="8.6">
        email from Gmail
      </text>

      <Pill x={228} y={171} width={78} label="Cancel" quiet />
      <Pill x={318} y={171} width={82} label="Continue" quiet />
      <Mark x={313} y={166} width={92} height={34} />
    </Screen>
  )
}

/* --------------------------------------------------------------- the app password */

function GoogleTwoStep() {
  return (
    <Screen host="myaccount.google.com">
      <Card />
      <Title>2-Step Verification</Title>
      <Line y={84} width={258} />
      <Line y={96} width={240} />
      <Line y={108} width={150} />

      <Pill x={98} y={136} width={176} label="Turn on 2-Step Verification" />
      <Mark x={93} y={131} width={186} height={34} />
    </Screen>
  )
}

function GoogleAppPasswordCreate() {
  return (
    <Screen host="myaccount.google.com">
      <Card />
      <Title>App passwords</Title>
      <Line y={84} width={258} />
      <Line y={96} width={210} />

      {/* The name box, already filled in the way the step says to fill it. */}
      <rect
        className={styles.field}
        x="98"
        y="122"
        width="184"
        height="32"
        rx="5"
        strokeWidth="1.2"
      />
      <rect className={styles.cardFill} x="106" y="118" width="50" height="8" />
      <text className={styles.muted} x="109" y="125" fontSize="8.5">
        App name
      </text>
      <text className={styles.text} x="109" y="143" fontSize="12">
        Halcyon
      </text>

      <Pill x={296} y={126} width={62} label="Create" />
      <Mark x={291} y={121} width={72} height={34} />
    </Screen>
  )
}

function GoogleAppPasswordShown() {
  return (
    <Screen host="myaccount.google.com">
      <Card />
      <Title>Generated app password</Title>
      <text className={styles.muted} x="98" y="83" fontSize="10.5">
        Your app password for your device
      </text>

      {/* Sixteen letters in four groups, as Google prints them. These spell nothing. */}
      <rect className={styles.code} x="98" y="96" width="260" height="40" rx="6" />
      <text className={styles.codeText} x="228" y="121" fontSize="15" textAnchor="middle">
        abcd efgh ijkl mnop
      </text>
      <Mark x={93} y={91} width={270} height={50} pointer={false} />

      <Line y={154} width={236} />
      <Line y={166} width={176} />
      <text className={styles.link} x="358" y="192" fontSize="11.5" textAnchor="end">
        Done
      </text>
    </Screen>
  )
}

const PICTURES: Record<GuidePicture, () => ReactNode> = {
  googleAccount: GoogleAccount,
  googleWarning: GoogleWarning,
  googleAdvanced: GoogleAdvanced,
  googleConsent: GoogleConsent,
  googleTwoStep: GoogleTwoStep,
  googleAppPasswordCreate: GoogleAppPasswordCreate,
  googleAppPasswordShown: GoogleAppPasswordShown,
}

export function GuidePictureView({ picture }: { picture: GuidePicture }) {
  const Picture = PICTURES[picture]

  return (
    <div className={styles.frame} data-picture={picture}>
      <Picture />
    </div>
  )
}
