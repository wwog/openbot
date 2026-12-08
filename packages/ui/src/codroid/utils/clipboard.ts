// 剪贴板：统一处理安全上下文缺失与旧浏览器回退，组件只关心「复制成功」。
// 桌面壳（preload）提供原生剪贴板时优先使用；否则走浏览器 API。

async function nativeCopy(text: string): Promise<boolean> {
  const api = (
    window as unknown as {
      api?: { dialog?: { copyText?: (value: string) => Promise<boolean> } }
    }
  ).api
  const copy = api?.dialog?.copyText
  if (typeof copy !== 'function') {
    return false
  }
  try {
    return (await copy(text)) === true
  } catch {
    return false
  }
}

export async function copyText(text: string): Promise<boolean> {
  if (await nativeCopy(text)) {
    return true
  }
  try {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text)
      return true
    }
    const area = document.createElement('textarea')
    area.value = text
    area.setAttribute('readonly', '')
    area.style.position = 'fixed'
    area.style.opacity = '0'
    document.body.appendChild(area)
    area.select()
    const ok = document.execCommand('copy')
    document.body.removeChild(area)
    return ok
  } catch {
    return false
  }
}
