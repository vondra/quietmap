// The sign-in mail: its links and its logo on the map's own origin, the link written out for a
// client that drops the button, the code in one line below the button and the link, never in the subject
// or the first lines a notification shows, one instruction for both the link and the code in both forms,
// nothing embedded (Gmail drops data: images).
import assert from 'node:assert/strict'
import test from 'node:test'
import { signInMail } from './mail.ts'
import { LINK_MS } from '../../../frontend/src/lib/sign-in-code.ts'

test('the sign-in mail links only its own origin, writes the link out and embeds nothing', () => {
  const url = 'https://quietmap.org/signin#AbC-123_x'
  const { subject, html, text } = signInMail(url, '482915')
  assert.match(subject, /Quiet Map/)
  const links = [...html.matchAll(/(?:href|src)="([^"]*)"/g)].map(match => match[1])
  assert.deepEqual(links.filter(link => link === url).length, 2)
  assert.ok(links.every(link => link.startsWith('https://quietmap.org/')), links.join(' '))
  assert.ok(links.includes('https://quietmap.org/icon-192.png'))
  assert.doesNotMatch(html, /data:/)
  assert.ok(text.includes(`\n${url}\n`))
  for (const part of [html, text]) assert.ok(part.includes(`within ${LINK_MS / 60_000} minutes`))
})

test("the sign-in mail names the code in one line below its link, not where a locked phone shows it, and tells how both work", () => {
  const url = 'https://quietmap.org/signin#AbC-123_x'
  const { subject, html, text } = signInMail(url, '482915')
  assert.doesNotMatch(subject, /\d/)
  assert.doesNotMatch(html.match(/<div style="display:none[^>]*>([^<]*)</)![1], /\d/)
  const words = html.replace(/<[^>]*>/g, '')
  assert.ok(words.indexOf('Code: 482915') > words.indexOf('Sign in\n'))
  assert.ok(text.indexOf('Code: 482915') > text.indexOf(url))
  for (const part of [words, text]) {
    assert.match(part, /\nCode: 482915\n/)
    assert.ok(part.includes("Open the link, or type the code in the map's field: either signs you in once, within 15 minutes, and using one spends both."))
    assert.ok(part.includes('no account is made unless its link or code is used'))
  }
})
