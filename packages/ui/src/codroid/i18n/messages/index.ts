// 词典汇总：中文是键的权威来源，英文按同一组键做完整性检查。

import { botEn, botZh } from './bot'
import { commonEn, commonZh } from './common'
import { dataEn, dataZh } from './data'
import { modelsEn, modelsZh } from './models'
import { projectEn, projectZh } from './project'
import { sessionEn, sessionZh } from './session'
import { settingsEn, settingsZh } from './settings'
import { sidebarEn, sidebarZh } from './sidebar'

export const zhCN = {
  ...commonZh,
  ...sidebarZh,
  ...botZh,
  ...projectZh,
  ...sessionZh,
  ...settingsZh,
  ...modelsZh,
  ...dataZh,
}

export type MessageKey = keyof typeof zhCN

/** 英文词典；缺键会在编译期报错。 */
export const en: Record<MessageKey, string> = {
  ...commonEn,
  ...sidebarEn,
  ...botEn,
  ...projectEn,
  ...sessionEn,
  ...settingsEn,
  ...modelsEn,
  ...dataEn,
}
