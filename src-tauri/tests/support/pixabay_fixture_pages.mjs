// 职责：构造独立的英文和中文 Pixabay 列表、详情、弹窗与错误响应样本。
// 输入：各语言的本地路径前缀。
// 输出：同源测试页面和不同元数据信号，不使用公网素材。
export function pages(locale) {
  const zh = locale === 'zh';
  const prefix = zh ? '/zh' : '';
  const listPath = `${prefix}/music/`;
  const path = (slug) => `${listPath}${slug}/`;
  const user = `${prefix}/users/winterauthor/`;
  const certificatePath = `${prefix}/license/certificate/642079/`;
  const rowTags = zh ? ['圣诞', '节日'] : ['christmas', 'Festive'];
  const crowdedTags = zh ? ['赛博朋克', '黑暗'] : ['cyberpunk', 'dark'];
  const dialog = zh ? `<section role="dialog" aria-modal="true">
    <p>音乐来自 <a href="${user}">冬季作者</a></p>
    <a href="${path('winter-642079')}?ref=modal">冬季</a>
    <a href="${certificatePath}" aria-label="下载许可证书">下载许可证书</a>
    <a href="${prefix}/license/must-not-load/" ping="/must-not-load">下载许可证书</a>
  </section>` : `<section class="DL-Modal">
    <h2>Nice one</h2><p>Music by <a href="${user}">Winter Author</a> from Pixabay</p>
    <a href="${path('winter-642079')}?ref=modal">Winter</a>
    <a href="${certificatePath}" aria-label="Download license certificate">Certificate</a>
  </section>`;
  const list = `<main><div>
    <article><a href="${path('winter-642079')}?ref=list#player">${zh ? '冬季' : 'Winter'}</a>
      <a href="${path('search/christmas')}"> ${rowTags[0]} </a><span data-tag="${rowTags[1]}">${rowTags[1]}</span></article>
    <article><a href="${path('future-999001')}">${zh ? '未来' : 'Future'}</a>
      <a href="${path('search/cyberpunk')}">${crowdedTags[0]}</a><a href="?mood=dark">${crowdedTags[1]}</a></article>
    <div><a href="${path('compact-777001')}">${zh ? '简单' : 'Compact'}</a></div>
    <div><a href="${path('test-777002')}">${zh ? '测试' : 'Tests'}</a><span data-tag>not-the-compact-row</span></div>
  </div></main><footer><a href="${prefix}/search/footer/">footer</a></footer>`;
  const hiddenDialog = `<div role="dialog" hidden><p>${zh ? '许可证书' : 'Nice one!'}</p>
    <a href="${prefix}/license/other/">${zh ? '下载许可证书' : 'Download certificate'}</a></div>`;
  const recording = zh ? {
    genre: ['节日', '圣诞'], keywords: '冬季，爵士；温馨, 钢琴, 假日, 管弦乐, 额外', about: { name: '简介标签' },
  } : {
    genre: ['Festive', 'CHRISTMAS'], keywords: 'winter, jazz, cozy, piano, holiday, orchestral, extra',
    about: { name: 'about tag' },
  };
  const detail = `<header><a href="${prefix}/search/navigation/">navigation</a></header>
    <main><a href="${path('search/christmas')}">${zh ? '圣诞' : 'Christmas'}</a>
    <a href="${path('search/page/2')}" rel="next alternate">next</a>
    <nav aria-label="BreadCrumb"><a href="${listPath}">${zh ? '音乐' : 'music'}</a>
      <a href="${path('acoustic')}">${zh ? '原声' : 'Acoustic'}</a></nav>
    </main><footer><a href="${prefix}/search/footer/">footer</a></footer>
    <meta NAME="KEYWORDS" content="${zh ? 'Pixabay，免版税，免费下载，音乐，雪' : 'pixabay, no copyright, royalty free, free download, music, snow'}">
    <script type="application/ld+json">${JSON.stringify({ '@graph': [
      { '@type': 'MusicRecording', ...recording }, { '@type': 'WebSite', keywords: 'site wide' },
    ] })}</script>`;
  const fetched = zh ? ['节日', '圣诞', '假日', '免费下载'] : ['Festive', 'Christmas', 'holiday', 'free download'];
  const compact = `<main><a href="${path('search/festive')}">${fetched[0]}</a></main>
    <script>fetch('/must-not-run')</script><img src="/must-not-load"><link rel="preload" href="/must-not-load">
    <script type="application/ld+json">${JSON.stringify({ genre: fetched[1], keywords: fetched.slice(2) })}</script>`;
  const html = (body) => `<!doctype html><html lang="${locale}"><body>${body}</body></html>`;
  return { listPath, path, certificatePath, rowTags, crowdedTags, fetched,
    list: html(list), dialog: html(list + dialog + hiddenDialog), detail: html(detail), compact };
}
