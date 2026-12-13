import type { Assignment, Control, RuntimeStatus, Update } from '../model.js'
export type Report = (value: Update) => void
export interface Engine {
  status(): Promise<{ runtime: RuntimeStatus; version: string }>
  execute(job: Assignment, dir: string, report: Report, authorize: () => void): Promise<void>
  control(run: string, action: Control): Promise<void>
  recover?(job: Assignment, dir: string): Promise<Update | undefined>
  close(): void
}
