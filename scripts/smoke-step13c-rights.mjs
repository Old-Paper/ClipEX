// 职责：在隔离 Release 的单选检查器与只读回环 MCP 中验收授权规则。
// 输入：隔离 WebView2 会话、两段合成 MP3、合成 Pixabay 来源与证书。
// 输出：折叠菜单、付费持久化、自动证书、署名复制、筛选及脱敏断言。
import assert from 'node:assert/strict';

const manual = ['royalty_free', 'attribution_required', 'paid_commercial', 'non_commercial', 'unknown'];
const badges = ['pixabay_certified', 'free_commercial', 'attribution_commercial', 'paid_commercial', 'non_commercial', 'unverified'];
const label = {
  unverified: '待核实', free_commercial: '免费可商用', paid_commercial: '付费可商用',
  pixabay_certified: 'Pixabay 证书商用', attribution_commercial: '署名可商用', non_commercial: '不可商用',
};
const searchTool = 'clipex_search_assets';
const certificateMarker = 'CLIPEX SYNTHETIC CERTIFICATE 13C-RIGHTS';
const certificate = `${certificateMarker}\nAsset ID: 131302\nFixture only; no real license granted.`;
const sourceUrl = 'https://example.invalid/clipex/synthetic-only-131302';
const author = 'ClipEX Synthetic Author';
const credit = `素材：${author} · 来源：Pixabay`;
const testId = (name) => `[data-testid="${name}"]`;
const rights = (name) => testId(`rights-${name}`);
const menu = rights('status-menu');
const option = (status) => rights(`status-${status}`);
const options = 'button[data-testid^="rights-status-"][aria-pressed]';
const shown = (page, selector) => page.eval((sel) => !!document.querySelector(sel)?.getClientRects().length, selector);

async function selectAsset(page, asset) {
  if (await page.eval(() => document.querySelector('[data-testid="toggle-inspector"]')?.getAttribute('aria-expanded') === 'false')) {
    await page.click(testId('toggle-inspector'));
  }
  await page.click(`[data-asset-id="${asset.id}"]`);
  await page.wait(`inspector selected ${asset.name}`, (selector, name) =>
    document.querySelector(selector)?.textContent.trim() === name, testId('inspector-filename'), asset.name);
}

async function collapsed(page, expected) {
  await page.wait(`single collapsed ${expected} badge and settled rights card`, (card, menuSelector, badge, optionSelector) => {
    const section = document.querySelector(`${card}[aria-busy="false"]`);
    const triggers = section?.querySelectorAll('[data-effective-badge]');
    const trigger = section?.querySelector(menuSelector);
    return triggers?.length === 1 && trigger?.dataset.effectiveBadge === badge &&
      trigger.getAttribute('aria-expanded') === 'false' && trigger.getClientRects().length > 0 &&
      [...section.querySelectorAll(optionSelector)].every((choice) => !choice.getClientRects().length);
  }, rights('card'), menu, expected, options);
  assert((await page.eval((sel) => document.querySelector(sel).textContent, menu)).includes(label[expected]));
  assert(!await shown(page, rights('error')), 'Rights UI displayed an error');
}

async function choose(page, status, badge) {
  await page.click(menu);
  await page.click(option(status));
  await collapsed(page, badge);
  assert.equal(await page.eval((sel) => document.querySelector(sel)?.getAttribute('aria-pressed'), option(status)), 'true');
}

async function checkChoices(page) {
  await page.click(menu);
  const visible = await page.eval((sel) => [...document.querySelectorAll(sel)]
    .filter((choice) => choice.getClientRects().length && !choice.disabled)
    .map((choice) => choice.dataset.testid), options);
  assert.deepEqual(visible, manual.map((status) => `rights-status-${status}`));
  assert(await shown(page, rights('certificate-auto')), 'Automatic certificate hint was missing');
  await page.click(option('paid_commercial'));
  await collapsed(page, 'paid_commercial');
}

async function getRule(page, invoke, asset, manualStatus, effective, usageFragment) {
  const { record, rights_rule: rule } = await invoke(page, 'get_asset_rights', { assetId: asset.id });
  assert.equal(record?.license_status, manualStatus);
  assert.equal(rule.effective_badge, effective);
  assert.equal(rule.effective_label, label[effective]);
  assert(rule.usage_rule.includes(usageFragment), `Missing expected usage condition for ${effective}`);
  await page.wait(`rendered ${effective} usage rule matches IPC`, (sel, expected) => {
    const element = document.querySelector(sel);
    return !!element?.getClientRects().length && element.textContent.trim() === expected;
  }, rights('usage-rule'), rule.usage_rule);
  return rule;
}

async function saveCertificateInInspector(page) {
  await page.click(rights('certificate-status'));
  await page.write(rights('certificate-text'), certificate);
  assert.equal(await page.eval((sel) => document.querySelector(sel).value, rights('certificate-text')), certificate);
  await page.click(rights('save-certificate'));
  await collapsed(page, 'pixabay_certified');
  await page.click(rights('certificate-status'));
  assert.equal(await page.eval((sel) => document.querySelector(sel).open, rights('certificate-details')), false);
}

async function expectCreditCopy(page) {
  // Capture the real button's payload in the isolated renderer, never the Windows clipboard.
  await page.eval(() => {
    const sink = [];
    Object.defineProperty(navigator.clipboard, 'writeText', { value: async (value) => { sink.push(value); } });
    Object.defineProperty(window, '__clipexStep13cCredit', { value: sink });
  });
  assert.equal(await page.eval((sel) => document.querySelector(sel)?.textContent, rights('attribution')), `${credit}（${sourceUrl}）`);
  await page.click(rights('copy-credit'));
  await page.wait('credit copy feedback', (sel) => document.querySelector(sel)?.textContent === '已复制简介署名', rights('copy-feedback'));
  assert.deepEqual(await page.eval(() => window.__clipexStep13cCredit), [`${credit}（${sourceUrl}）`]);
}

function safeSearch(client, rootId, library) {
  return async (filters, expected) => {
    const result = await client.call(searchTool, { root_id: rootId, media_kind: 'audio', ...filters });
    assert.equal(result.total, expected.length);
    assert.deepEqual(result.items.map(({ asset_id }) => asset_id).sort(), [...expected].sort());
    const serialized = JSON.stringify(result);
    for (const secret of [certificateMarker, sourceUrl, JSON.stringify(library).slice(1, -1)]) {
      assert(!serialized.toLowerCase().includes(secret.toLowerCase()), 'MCP search disclosed private rights data or an absolute path');
    }
    assert(!/"(?:certificate_text|source_url|abs_path)"\s*:/.test(serialized), 'MCP search returned a private field');
    return result.items;
  };
}

function checkRules(items, expected) {
  for (const { asset_id: id, rights: actual } of items) {
    const { attribution_line: _uiCredit, ...rule } = expected[id];
    for (const [key, value] of Object.entries(rule)) assert.equal(actual[key], value, `MCP/IPC rights mismatch for ${key}`);
    assert.equal(actual.attribution_line, rule.attribution_required ? credit : null);
  }
}

async function checkReadOnly(client, verifiedAsset) {
  const tool = client.tools.find(({ name }) => name === searchTool);
  assert(tool?.annotations.readOnlyHint && tool.annotations.openWorldHint === false, 'Search is not advertised as read-only and local');
  const props = tool.inputSchema.properties;
  assert.deepEqual([...props.rights_badge.enum].sort(), [...badges].sort());
  assert.equal(props.commercial_allowed.type, 'boolean');
  assert.equal(props.attribution_required.type, 'boolean');
  assert(!client.tools.some(({ name }) => /(?:rights|certificate)/.test(name)), 'MCP exposed a rights or certificate tool');
  await assert.rejects(client.call(searchTool, { rights_badge: 'not_a_rights_badge' }), { rpcCode: -32000, toolCode: 'invalid_arguments' });
  await assert.rejects(client.call('clipex_batch_update_assets', { items: [{ asset_id: verifiedAsset.id, rating: 5 }] }),
    { rpcCode: -32001, toolCode: 'mcp_write_disabled' });
  assert.deepEqual((await client.call('clipex_list_recent_batches')).items, []);
}

export async function exerciseRights(page, client, { rootId, assets: [paid, pixabay], library, invoke }) {
  const search = safeSearch(client, rootId, library);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1100, height: 740, deviceScaleFactor: 1, mobile: false });
  await selectAsset(page, paid);
  await collapsed(page, 'unverified');
  const unknown = await search({ rights_badge: 'unverified' }, [paid.id, pixabay.id]);
  assert(unknown.every(({ rights: rule }) => rule.commercial_allowed === null), 'Unverified must not be classified as non-commercial');
  await search({ commercial_allowed: false }, []);
  await checkChoices(page);
  const firstPaid = await getRule(page, invoke, paid, 'paid_commercial', 'paid_commercial', '须先购买或确认');
  // Reopen the inspector to force a fresh IPC read without aborting unrelated Tauri IPC via Page.reload.
  await selectAsset(page, pixabay);
  await collapsed(page, 'unverified');
  await selectAsset(page, paid);
  await collapsed(page, 'paid_commercial');
  const persisted = await getRule(page, invoke, paid, 'paid_commercial', 'paid_commercial', '须先购买或确认');
  assert.deepEqual(persisted, firstPaid);
  assert.equal(persisted.commercial_allowed, true);

  // Seed only the synthetic source fields; the certificate is saved through the real inspector.
  const seeded = await invoke(page, 'save_asset_rights', { request: {
    asset_id: pixabay.id, source_platform: 'Pixabay', author_name: author, source_url: sourceUrl,
    source_asset_id: '131302', license_label: 'Pixabay Content License', license_status: 'royalty_free',
  } });
  assert.equal(seeded.rights_rule.effective_badge, 'free_commercial');
  await selectAsset(page, pixabay);
  await collapsed(page, 'free_commercial');
  assert(await shown(page, rights('certificate-recommended')), 'Free Pixabay source lacked the certificate recommendation');
  await saveCertificateInInspector(page);
  const verified = await getRule(page, invoke, pixabay, 'royalty_free', 'pixabay_certified', '保留 Pixabay 证书');
  assert.equal(verified.certificate_verified, true);
  assert(!await shown(page, rights('certificate-recommended')), 'Saved certificate did not clear the recommendation');
  assert.equal((await invoke(page, 'get_asset_rights', { assetId: pixabay.id })).record.certificate_text, certificate);

  const initialRules = { [paid.id]: persisted, [pixabay.id]: verified };
  checkRules(await search({ commercial_allowed: true, attribution_required: false }, [paid.id, pixabay.id]), initialRules);
  checkRules(await search({ rights_badge: 'paid_commercial', tag: paid.tag }, [paid.id]), initialRules);
  const [certified] = await search({ rights_badge: 'pixabay_certified' }, [pixabay.id]);
  assert.equal(certified.rights.has_certificate, true);
  checkRules([certified], initialRules);

  await choose(page, 'attribution_required', 'attribution_commercial');
  const attributed = await getRule(page, invoke, pixabay, 'attribution_required', 'attribution_commercial', '片尾或发布说明中署名');
  await expectCreditCopy(page);
  checkRules(await search({ commercial_allowed: true, attribution_required: true }, [pixabay.id]), { [pixabay.id]: attributed });
  await search({ rights_badge: 'attribution_commercial', attribution_required: false }, []);
  await choose(page, 'non_commercial', 'non_commercial');
  const denied = await getRule(page, invoke, pixabay, 'non_commercial', 'non_commercial', '不得用于商单');
  checkRules(await search({ commercial_allowed: false }, [pixabay.id]), { [pixabay.id]: denied });
  await choose(page, 'royalty_free', 'pixabay_certified');
  checkRules(await search({ rights_badge: 'pixabay_certified' }, [pixabay.id]), initialRules);
  await checkReadOnly(client, pixabay);
  assert.equal((await invoke(page, 'get_asset_detail', { assetId: pixabay.id })).card.rating, 0);
  return { collapsedBadges: 1, manualChoices: manual.length, paidPersistedAfterReopen: true,
    pixabayAutoCertified: true, creditCopiedInRenderer: true, mcpRightsFilters: 3, mcpWritesDenied: true,
    mcpPrivateRightsFieldsDisclosed: false };
}
