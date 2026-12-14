import { z } from 'zod'
import { canonical } from '../security/intent.js'
import { confirmSignature } from '../security/admission.js'
import { requireThat } from '../errors.js'

export const role = z.enum(['sync', 'link', 'browser'])
export type Role = z.infer<typeof role>
const sig = z.string().regex(/^[\w-]{128}$/)
export const greeting = z.strictObject({ version: z.literal(2), role, random: z.uuid() })
export type Greeting = z.infer<typeof greeting>
export const answer = z.strictObject({ nonce: z.uuid(), signature: sig })
export const signed = z.strictObject({ signature: sig })
export const ready = z.strictObject({ ready: z.literal(true) })
export function challengeFor(
  from: 'relay' | 'coordinator',
  hello: Greeting,
  nonce: string,
  binding: string,
) {
  return new TextEncoder().encode(
    canonical(['melody-relay-v2', from, hello.role, hello.random, nonce, binding]),
  )
}
export async function checkRelay(hello: Greeting, body: unknown, expected: string, channel: string) {
  const res = answer.parse(body)
  requireThat(
    await confirmSignature(expected, challengeFor('relay', hello, res.nonce, channel), res.signature),
    '中继身份校验失败',
    403,
  )
  return res.nonce
}
export const mismatch = '中继身份核验失败，已阻止发送。请通过可信直连核对地址与指纹。'
