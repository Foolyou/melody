import { randomUUID } from 'node:crypto'
import type { Assignment, Control, Plan, RuntimeStatus, Update } from '../src/model.js'
import type { Engine, Report } from '../src/manager/engine.js'
import { Failure } from '../src/errors.js'

export class Controlled implements Engine {
  jobs: Assignment[] = []
  live = new Map<string, { report: Report; finish: () => void }>()
  controls: Control[] = []
  runtime: RuntimeStatus = 'ready'
  version = '1.0.0'
  initial?: (job: Assignment) => Update
  plan?: Plan

  async status() {
    return { runtime: this.runtime, version: this.version }
  }

  async execute(job: Assignment, _dir: string, report: Report) {
    this.jobs.push(job)
    if (job.mode === 'plan' && this.plan) {
      report({ kind: 'done', text: '', plan: structuredClone(this.plan) })
      return
    }
    const output = this.initial?.(job)
    if (output && ['done', 'failed', 'blocked', 'stopped'].includes(output.kind)) {
      report(output)
      return
    }
    return new Promise<void>((resolve) => {
      this.live.set(job.id, { report, finish: resolve })
      report(output ?? { kind: 'progress', text: '测试任务执行中' })
    })
  }

  complete(id: string, reply = '已记录任务结果') {
    const entry = this.live.get(id)
    if (!entry) throw new Error('Missing task')
    this.live.delete(id)
    entry.report({ kind: 'done', text: reply })
    entry.finish()
  }

  ask(id: string, input = false, command = 'node --version') {
    const entry = this.live.get(id)
    if (!entry) throw new Error('Missing task')
    entry.report({
      kind: 'ask',
      request: input
        ? {
            id: randomUUID(),
            kind: 'input',
            title: '请确认范围',
            detail: '',
            questions: [{ id: 'scope', label: '在哪个平台验证？', options: ['桌面', '手机'] }],
          }
        : {
            id: randomUUID(),
            kind: 'approval',
            title: '确认运行检查',
            reason: '仅验证指定版本',
            detail: command,
            folder: '.',
          },
    })
  }

  async control(id: string, action: Control) {
    const item = this.live.get(id)
    if (!item) throw new Failure('尚未开始')
    this.controls.push(action)
    if (action.kind === 'stop') {
      item.report({ kind: 'stopped', text: '确认中止' })
      this.live.delete(id)
      item.finish()
    }
    if (action.kind === 'answer')
      item.report({ kind: 'resumed', text: action.reply.accept ? '已批准' : '已拒绝' })
  }
  close() {
    for (const item of this.live.values()) item.finish()
    this.live.clear()
  }
}
