import { render } from '@testing-library/react'
import { describe, expect, it } from 'vitest'

import { GuidePictureView } from '@/features/accounts/GuidePictures'
import type { GuidePicture } from '@/lib/generated/GuidePicture'

/**
 * The pictures a guide shows: one of Google's screens each, drawn, with the thing to press
 * marked.
 *
 * They are drawings, so nothing checks them against Google's pages but a person looking. What
 * can be checked is what they are for. Each spells out, in Google's own words, the heading that
 * tells the user which page they are on and the control the step is about. And none of them
 * shows anybody's address or a real password, which is why they are drawn and not photographed.
 */

/**
 * The words each picture has to carry. A `Record` over the type, so that a picture added to
 * the core and not drawn here fails to compile before it fails to render.
 */
const WORDS: Record<GuidePicture, readonly string[]> = {
  googleAccount: ['accounts.google.com', 'Choose an account'],
  googleWarning: [
    'accounts.google.com',
    'Google hasn’t verified this app',
    'Advanced',
    'BACK TO SAFETY',
  ],
  googleAdvanced: ['Google hasn’t verified this app', 'Hide Advanced', 'Go to Halcyon (unsafe)'],
  googleConsent: ['accounts.google.com', 'Halcyon wants', 'email from Gmail', 'Cancel', 'Continue'],
  googleTwoStep: ['myaccount.google.com', '2-Step Verification', 'Turn on 2-Step Verification'],
  googleAppPasswordCreate: [
    'myaccount.google.com',
    'App passwords',
    'App name',
    'Halcyon',
    'Create',
  ],
  googleAppPasswordShown: ['Generated app password', 'abcd efgh ijkl mnop', 'Done'],
}

const PICTURES = Object.keys(WORDS) as GuidePicture[]

describe('the pictures in a guide', () => {
  it.each(PICTURES)('%s spells out the heading and the control the step is about', (picture) => {
    const { container } = render(<GuidePictureView picture={picture} />)

    const labels = [...container.querySelectorAll('text')].map((node) => node.textContent)
    for (const words of WORDS[picture]) {
      expect(labels, `${picture} should read “${words}”`).toContain(words)
    }
  })

  it.each(PICTURES)('%s marks one thing, and is left to the sentence beside it', (picture) => {
    const { container } = render(<GuidePictureView picture={picture} />)

    const drawing = container.querySelector('svg')
    // Hidden from a screen reader: the sentence beside it is the instruction, in words.
    expect(drawing).toHaveAttribute('aria-hidden', 'true')
    // One ring. Two would be a picture that does not say which.
    expect(container.querySelectorAll('rect[stroke-width="2"]')).toHaveLength(1)
  })

  it('shows nobody’s address and no password that could be one', () => {
    for (const picture of PICTURES) {
      const { container, unmount } = render(<GuidePictureView picture={picture} />)
      const drawn = container.textContent

      expect(drawn, picture).not.toContain('@')
      unmount()
    }

    // The sixteen letters are the alphabet's first sixteen: plainly an example.
    const { container } = render(<GuidePictureView picture="googleAppPasswordShown" />)
    expect(container.textContent).toContain('abcd efgh ijkl mnop')
  })
})
