// 时间与数值的展示工具。保持纯函数，便于测试与复用。

import { getLocale, t, tn } from '../i18n'

const MINUTE = 60_000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR

function pad(value: number): string {
  return value < 10 ? `0${value}` : String(value)
}

function dateFormatter(
  options: Intl.DateTimeFormatOptions,
): Intl.DateTimeFormat {
  return new Intl.DateTimeFormat(getLocale(), options)
}

/** 09:42；小时/分钟跟随当前语言环境。 */
export function formatClock(timestamp: number): string {
  return dateFormatter({ hour: '2-digit', minute: '2-digit' }).format(
    new Date(timestamp),
  )
}

/** 同年内的月日，例如「12月1日」/「Dec 1」。 */
function formatMonthDay(date: Date): string {
  return dateFormatter({ month: 'short', day: 'numeric' }).format(date)
}

/** 带年份的完整日期，例如「2026年12月1日」/「Dec 1, 2026」。 */
function formatFullDate(date: Date): string {
  return dateFormatter({
    year: 'numeric',
    month: 'short',
    day: 'numeric',
  }).format(date)
}

/** 会话列表使用：今天显示时间，昨天显示“昨天”，更早显示日期。 */
export function formatRelativeTime(
  timestamp: number,
  now = Date.now(),
): string {
  const date = new Date(timestamp)
  const today = new Date(now)
  const startOfToday = new Date(
    today.getFullYear(),
    today.getMonth(),
    today.getDate(),
  ).getTime()
  const diff =
    startOfToday -
    new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime()

  if (diff <= 0) return formatClock(timestamp)
  if (diff === DAY) return t('common.yesterday')
  if (diff < 7 * DAY) {
    const days = Math.round(diff / DAY)
    return tn('common.daysAgo', days, { days })
  }
  if (date.getFullYear() === today.getFullYear()) {
    return formatMonthDay(date)
  }
  return formatFullDate(date)
}

/** 活动流使用：今天 / 昨天 / 12 月 1 日 */
export function formatDayLabel(timestamp: number, now = Date.now()): string {
  const date = new Date(timestamp)
  const today = new Date(now)
  const startOfToday = new Date(
    today.getFullYear(),
    today.getMonth(),
    today.getDate(),
  ).getTime()
  const startOfDate = new Date(
    date.getFullYear(),
    date.getMonth(),
    date.getDate(),
  ).getTime()
  const diff = startOfToday - startOfDate
  if (diff <= 0) return t('common.today')
  if (diff === DAY) return t('common.yesterday')
  if (date.getFullYear() === today.getFullYear()) {
    return formatMonthDay(date)
  }
  return formatFullDate(date)
}

/** 420ms / 1.8s / 2m 05s */
export function formatDuration(ms?: number): string {
  if (ms === undefined || ms === null || Number.isNaN(ms)) return ''
  if (ms < 1000) return `${Math.max(1, Math.round(ms))}ms`
  if (ms < 10_000) return `${(ms / 1000).toFixed(1)}s`
  if (ms < MINUTE) return `${Math.round(ms / 1000)}s`
  const minutes = Math.floor(ms / MINUTE)
  const seconds = Math.round((ms % MINUTE) / 1000)
  return seconds > 0 ? `${minutes}m ${pad(seconds)}s` : `${minutes}m`
}

/** 0.62 -> 62% */
export function formatPercent(value?: number): string {
  if (value === undefined || Number.isNaN(value)) return ''
  return `${Math.round(Math.min(1, Math.max(0, value)) * 100)}%`
}

/** Token 数：999 / 1.2k / 24.8k / 1.3m。统计里优先保持短。 */
export function formatTokens(value?: number): string {
  if (value === undefined || Number.isNaN(value)) return '—'
  if (value < 1000) return String(Math.round(value))
  if (value < 100_000) {
    const digits = value < 10_000 ? 1 : 0
    return `${(value / 1000).toFixed(digits)}k`
  }
  if (value < 1_000_000) return `${Math.round(value / 1000)}k`
  return `${(value / 1_000_000).toFixed(1)}m`
}

export { DAY, HOUR, MINUTE }
