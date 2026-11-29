// Keep open explanations in a shared article address and make its footer email directly clickable.
const contact = document.querySelector<HTMLAnchorElement>('[data-about-contact]')
if (contact) {
  // Keep the whole address out of the footer shared by every article.
  const address = ['info', 'quietmap.org'].join('@')
  contact.href = `mailto:${address}`
  contact.textContent = address
}

const details = [...document.querySelectorAll<HTMLDetailsElement>('.about-prose details[id]')]
function readAddress() {
  const opened = new URLSearchParams(location.search).get('open')?.split(',') ?? []
  for (const detail of details) detail.open = opened.includes(detail.id)
  try { document.getElementById(decodeURIComponent(location.hash.slice(1)))?.scrollIntoView() } catch { /* No valid section. */ }
}
readAddress()
window.addEventListener('popstate', readAddress)
for (const detail of details) {
  detail.addEventListener('toggle', () => {
    const url = new URL(location.href)
    const opened = details.filter(item => item.open).map(item => item.id).join(',')
    if (opened === (url.searchParams.get('open') ?? '')) return
    if (opened) url.searchParams.set('open', opened)
    else url.searchParams.delete('open')
    if (detail.open) url.hash = detail.id
    history.replaceState(null, '', url)
  })
}
