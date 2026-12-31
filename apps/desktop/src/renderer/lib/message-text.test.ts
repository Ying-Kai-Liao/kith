import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../shared/models.ts'
import { quoteOf, withQuote } from '../views/thread/reply-quote.ts'
import { bodyParts, mentionParts, quotedEntry, splitQuote } from './message-text.ts'

const entry = (id: string, text: string) => ({ id, kind: 'agent', data: { text } }) as unknown as Entry

test('a reply splits back into its quote and what was written, and finds the writer', () => {
  const first = entry('a', 'The back is plain.')
  const sent = withQuote('can you send it?', first.data.text!)
  const { quote, body } = splitQuote(sent)
  assert.equal(body, 'can you send it?')
  assert.equal(quote, quoteOf(first.data.text))
  const reply = entry('b', sent)
  assert.equal(quotedEntry([first, reply], reply, quote!), first)
  assert.deepEqual(splitQuote('> not a reply'), { quote: null, body: '> not a reply' })
})

test('@ names are cut out, longest first, and an address is left alone', () => {
  const people = [{ name: 'Ines', you: false }, { name: 'Ines Duarte', you: true }, { name: '林書瑜', you: false }]
  assert.deepEqual(mentionParts('@Ines Duarte and @林書瑜 hi a@Ines.example @Inesa', people), [
    { text: '@Ines Duarte', mention: 'you' },
    { text: ' and ' },
    { text: '@林書瑜', mention: 'other' },
    { text: ' hi a@Ines.example @Inesa' },
  ])
})

test('links and mentions in one message, and an "@" inside an address stays in it', () => {
  const people = [{ name: 'Ines', you: false }]
  assert.deepEqual(bodyParts('@Ines see https://northgate.example/@Ines now', people), [
    { text: '@Ines', mention: 'other' },
    { text: ' see ' },
    { text: 'https://northgate.example/@Ines', href: 'https://northgate.example/@Ines' },
    { text: ' now' },
  ])
  assert.deepEqual(bodyParts('www.northgate.example', people), [{ text: 'www.northgate.example', href: 'https://www.northgate.example' }])
})
