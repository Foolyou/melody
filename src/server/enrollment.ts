import { z } from 'zod'
import { Failure, requireThat } from '../errors.js'
import { knock, lockbox, type Destination } from '../security/admission.js'
import type { Admission } from './admission.js'

const first = z.strictObject({ join: z.literal('identity'), body: knock })
const last = z.strictObject({ join: z.enum(['pair', 'register']), body: lockbox })
type Finish = (purpose: Destination, body: z.infer<typeof lockbox>, channel: string) => Promise<unknown>

export function relayEnrollment(admission: Admission, finish: Finish, denied: () => void) {
  const attempts = new Set<symbol>()
  let failures = 0
  let reset = 0
  function budget() {
    if (Date.now() >= reset) {
      reset = Date.now() + 60000
      failures = 0
    }
    requireThat(failures + attempts.size < 8, '配对尝试过多', 429)
  }
  return (channel: string) => {
    let phase: 'initial' | 'pending' | 'proved' | 'closed' = 'initial'
    let nonce = ''
    let purpose = ''
    return async (frame: unknown) => {
      try {
        budget()
        requireThat(channel.length === 43, '连接没有绑定', 403)
        if (phase === 'initial') {
          phase = 'pending'
          const { body } = first.parse(frame)
          requireThat(body.purpose !== 'upgrade', '请直连升级', 403)
          nonce = body.nonce
          purpose = body.purpose
          const value = await admission.identify(body, channel, true)
          phase = 'proved'
          return { status: 200, value }
        }
        requireThat(phase === 'proved', '核验已失效', 403)
        phase = 'closed'
        const { join, body } = last.parse(frame)
        requireThat(join === purpose && body.nonce === nonce, '核验不匹配', 403)
        const id = Symbol()
        attempts.add(id)
        try {
          return { status: 200, value: await finish(join, body, channel) }
        } catch (error) {
          failures++
          denied()
          throw error
        } finally {
          attempts.delete(id)
        }
      } catch (error) {
        phase = 'closed'
        return { status: error instanceof Failure ? error.status : 400, value: {} }
      }
    }
  }
}
