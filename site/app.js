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

  // 要素の中に置けない文言（<title> の文字・meta の content・img の alt）は、英語を HTML にそのまま
  // 書き、日本語を data-text-ja / data-content-ja / data-alt-ja に持つ。最初に切り替えるときに、
  // 英語を data-text-en などへ写しておき、言語に合わせてどちらかを入れる。
  const TRANSLATED = [
    {
      key: 'text',
      get: (el) => el.textContent.trim(),
      set: (el, value) => {
        el.textContent = value
      }
    },
    {
      key: 'content',
      get: (el) => el.getAttribute('content'),
      set: (el, v) => el.setAttribute('content', v)
    },
    { key: 'alt', get: (el) => el.getAttribute('alt'), set: (el, v) => el.setAttribute('alt', v) }
  ]

  const applyTranslatedAttributes = (lang) => {
    TRANSLATED.forEach(({ key, get, set }) => {
      document.querySelectorAll(`[data-${key}-ja]`).forEach((el) => {
        if (!el.hasAttribute(`data-${key}-en`)) {
          el.setAttribute(`data-${key}-en`, get(el) || '')
        }
        set(el, el.getAttribute(`data-${key}-${lang}`))
      })
    })
  }

  const applyLang = (lang) => {
    document.documentElement.lang = lang
    applyTranslatedAttributes(lang)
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
