// EN / JA の切り替え。
// 文言は要素ごとに data-lang="en" / data-lang="ja" で両方を持ち、<html lang> に合わない方を CSS で隠す。
// 初期の言語は、保存した選択 → ブラウザの言語（navigator.language）の順で決める。
// <head> で同期的に読み込み、本文が描画される前に <html lang> を決める（英語が一瞬見えるのを避ける）。
;(() => {
  const STORAGE_KEY = 'tell-lang'
  const SUPPORTED = ['en', 'ja']

  const savedLang = () => {
    try {
      const value = window.localStorage.getItem(STORAGE_KEY)
      return SUPPORTED.includes(value) ? value : null
    } catch {
      return null
    }
  }

  const browserLang = () =>
    (navigator.language || '').toLowerCase().startsWith('ja') ? 'ja' : 'en'

  const applyLang = (lang) => {
    document.documentElement.lang = lang
    document.querySelectorAll('[data-set-lang]').forEach((button) => {
      const selected = button.getAttribute('data-set-lang') === lang
      button.setAttribute('aria-pressed', selected ? 'true' : 'false')
    })
  }

  const setLang = (lang) => {
    applyLang(lang)
    try {
      window.localStorage.setItem(STORAGE_KEY, lang)
    } catch {
      // 保存できなくても（ストレージが使えないブラウザなど）、表示の切り替えは行う
    }
  }

  document.documentElement.lang = savedLang() || browserLang()

  document.addEventListener('DOMContentLoaded', () => {
    applyLang(document.documentElement.lang)
    document.querySelectorAll('[data-set-lang]').forEach((button) => {
      button.addEventListener('click', () => setLang(button.getAttribute('data-set-lang')))
    })
  })
})()
