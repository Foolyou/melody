export class Failure extends Error {
  constructor(
    message: string,
    readonly status = 400,
  ) {
    super(message)
  }
}

export function requireThat(value: unknown, message: string, status = 400): asserts value {
  if (!value) throw new Failure(message, status)
}

export function known<T>(items: T[], match: (item: T) => boolean): T {
  const item = items.find(match)
  requireThat(item, '资源不可用或未获授权', 403)
  return item
}

export const messageOf = (err: unknown, fallback = '操作未完成，请检查服务状态') =>
  err instanceof Failure ? err.message : fallback
