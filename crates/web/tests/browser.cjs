// Checks the built web demo in Chrome. `make browser-check` runs it against
// crates/server/examples/canned.rs. Takes the address of the server.
//
// CHROME can name the browser to use, and SCREENSHOTS a folder for pictures.

const { chromium, devices } = require('playwright-core');

const base = process.argv[2];
const API = '**/pulse/graph*';
const phone = { ...devices['iPhone 13'], defaultBrowserType: undefined };
const desktop = { viewport: { width: 1280, height: 850 } };

let failed = 0;
const errors = [];

function check(name, ok, detail = '') {
  if (!ok) failed += 1;
  console.log(ok ? 'ok    ' : 'FAILED', name, detail);
}

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

async function until(condition) {
  for (let i = 0; i < 250 && !(await condition()); i += 1) await sleep(20);
}

/** Changes the real reply, so that a renamed field is noticed. */
const edited = change => async route => {
  const response = await route.fetch();
  const json = await response.json();
  change(json);
  await route.fulfill({ response, json });
};

const overflow = page => page.evaluate(() => {
  const root = document.documentElement;
  return root.scrollWidth - root.clientWidth;
});

const clippedLabels = page => page.$$eval('.labels text', labels => {
  const graph = document.querySelector('.graph > svg').getBoundingClientRect();
  return labels.filter(label => {
    const box = label.getBoundingClientRect();
    return box.left < graph.left - 1 || box.right > graph.right + 1 || box.bottom > graph.bottom + 1;
  }).length;
});

/** Labels under something else, such as the node of another topic. */
const coveredLabels = page => page.$$eval('.labels text', labels => labels.filter(label => {
  const box = label.getBoundingClientRect();
  const y = box.top + box.height / 2;
  return [0.05, 0.25, 0.5, 0.75, 0.95].some(part =>
    !document.elementFromPoint(box.left + part * box.width, y)?.closest('.labels'));
}).length);

const smallestTarget = page => page.$$eval('g.node .tap', circles =>
  Math.min(...circles.map(circle => circle.getBoundingClientRect().width)));

const focused = page => page.evaluate(() => document.activeElement.id);

const checks = {
  async 'cards on a phone'(open) {
    const page = await open(phone);
    await page.goto(base);
    await page.waitForSelector('.card');
    check('opens on cards, one for each topic', await page.locator('.card').count() === 10);
    check('no sideways scroll', await overflow(page) === 0);
    check('the start-up message is gone', await page.locator('#fallback').count() === 0);
    const rust = page.locator('.card', { has: page.getByRole('heading', { name: 'Rust' }) });
    check('says which topics share posts', /Shares posts with .*Python \(2\)/.test(await rust.innerText()));
    check('shows the time with its date', /, \d+ \w+, \d\d:\d\d UTC/.test(await page.locator('header p').innerText()));
    const title = page.getByText('does not stop');
    const lines = await title.evaluate(e => e.getClientRects().length > 0 && e.scrollWidth <= e.clientWidth && e.clientHeight > 30);
    check('long titles wrap', lines);
    if (process.env.SCREENSHOTS) await page.screenshot({ path: `${process.env.SCREENSHOTS}/cards.png` });
  },

  async 'graph on a phone'(open) {
    const page = await open(phone);
    await page.goto(base);
    await page.getByRole('button', { name: 'Graph' }).tap();
    await page.waitForSelector('g.node');
    check('no sideways scroll', await overflow(page) === 0);
    check('targets are at least 44 px', await smallestTarget(page) >= 44, (await smallestTarget(page)).toFixed(1));
    check('labels stay inside', await clippedLabels(page) === 0);
    check('nodes do not cover labels', await coveredLabels(page) === 0);
    check('nodes name their links', await page.getByRole('button', { name: /^Rust, shares posts with .*Python/ }).count() === 1);
    await page.locator('g.node').first().tap();
    await page.waitForSelector('.graph .card');
    check('a tap opens the card', await page.locator('g.node[aria-pressed=true]').count() === 1);
    if (process.env.SCREENSHOTS) await page.screenshot({ path: `${process.env.SCREENSHOTS}/graph.png`, fullPage: true });
  },

  async 'other screen sizes'(open) {
    const small = await open({ viewport: { width: 320, height: 568 }, hasTouch: true, isMobile: true });
    await small.goto(base);
    await small.waitForSelector('.card');
    check('no sideways scroll at 320 px', await overflow(small) === 0);

    const narrow = await open({ viewport: { width: 360, height: 640 }, hasTouch: true, isMobile: true });
    await narrow.goto(base);
    await narrow.getByRole('button', { name: 'Graph' }).tap();
    await narrow.waitForSelector('g.node');
    check('44 px targets at 360 px', await smallestTarget(narrow) >= 44, (await smallestTarget(narrow)).toFixed(1));

    const sideways = await open({ viewport: { width: 844, height: 390 }, hasTouch: true, isMobile: true });
    await sideways.goto(base);
    await sideways.waitForSelector('.card');
    check('a phone held sideways opens on cards', await sideways.locator('g.node').count() === 0);
    await sideways.getByRole('button', { name: 'Graph' }).tap();
    await sideways.waitForSelector('g.node');
    check('44 px targets on it', await smallestTarget(sideways) >= 44, (await smallestTarget(sideways)).toFixed(1));
  },

  async 'the longest label at every place'(open) {
    const page = await open(phone);
    await page.route(API, edited(json => json.nodes.forEach(node => { node.label = 'Cloud / Infrastructure'; })));
    await page.goto(base);
    await page.getByRole('button', { name: 'Graph' }).tap();
    await page.waitForSelector('g.node');
    check('fits', await clippedLabels(page) === 0);
  },

  async trends(open) {
    const page = await open(phone);
    await page.route(API, edited(json => {
      json.trend_since = '2026-01-01T03:12:00.5Z';
      json.nodes.forEach((node, i) => { node.trend = i ? 1.5 : 2; node.earlier_mentions = i ? 2 : 0; });
    }));
    await page.goto(base);
    await page.waitForSelector('.card');
    const [first, second] = await page.locator('.card dl').allInnerTexts();
    check('say since when', /since 1 Jan, 03:12 UTC/i.test(second) && second.includes('50%'));
    check('a topic without earlier mentions is new', first.includes('New') && !first.includes('100%'));
    check('fit on a phone', await overflow(page) === 0);
  },

  async 'a desktop'(open) {
    const page = await open(desktop);
    await page.goto(base);
    await page.waitForSelector('g.node');
    await page.locator('g.node').nth(1).focus();
    await page.keyboard.press('Enter');
    check('opens on the graph, and Enter opens a card', await page.locator('.graph .card').count() === 1);
    await page.setViewportSize({ width: 390, height: 800 });
    const svg = page.locator('.graph > svg');
    await until(async () => await svg.getAttribute('viewBox') === '0 0 360 440');
    check('the graph follows the window size', await svg.getAttribute('viewBox') === '0 0 360 440');
    await page.getByRole('button', { name: 'Cards' }).click();
    check('cards have no legend', await page.locator('.legend').count() === 0);
  },

  async 'a refresh'(open) {
    const page = await open({ viewport: { width: 1280, height: 560 } });
    await page.clock.install();
    let served = 0;
    await page.route(API, edited(json => { json.captured_at = `2026-01-01T0${served++}:00:00Z`; }));
    await page.goto(base);
    await page.waitForSelector('g.node');
    await page.locator('.legend summary').click();
    await page.locator('g.node').first().focus();
    await page.keyboard.press('Enter');
    const id = await focused(page);
    await page.evaluate(() => { window.before = document.activeElement; scrollTo(0, 1e5); });
    const top = await page.evaluate(() => scrollY);
    await page.clock.runFor(61_000);
    await page.waitForFunction(() => document.querySelector('header p').textContent.includes('01:00'));
    await page.clock.runFor(100);
    check('keeps the open card', await page.locator('.graph .card').count() === 1);
    check('keeps the legend open', await page.locator('.legend').getAttribute('open') !== null);
    const redrawn = await page.evaluate(() => document.activeElement !== window.before);
    check('keeps the focus', id.startsWith('topic-') && redrawn && await focused(page) === id);
    check('does not scroll', top > 0 && await page.evaluate(() => scrollY) === top);
  },

  async 'a slow reply'(open) {
    const page = await open(desktop);
    await page.clock.install();
    let asked = 0;
    let release;
    const released = new Promise(resolve => { release = resolve; });
    await page.route(API, async route => {
      asked += 1;
      const number = asked;
      if (number === 2) await released;
      await edited(json => { json.captured_at = `2026-01-01T0${number}:00:00Z`; })(route);
    });
    await page.goto(base);
    await page.waitForSelector('g.node');
    const again = () => page.evaluate(() => document.dispatchEvent(new Event('visibilitychange', { bubbles: true })));
    await again();
    await until(() => asked === 2);
    await again();
    await page.waitForFunction(() => document.querySelector('header p').textContent.includes('03:00'));
    const late = page.waitForResponse(API);
    release();
    await late;
    await sleep(200);
    check('does not replace a later one', (await page.locator('header p').innerText()).includes('03:00'));
  },

  async 'a hidden tab'(open) {
    const page = await open(desktop);
    await page.addInitScript(() => {
      window.isHidden = false;
      Object.defineProperty(document, 'hidden', { get: () => window.isHidden });
    });
    await page.clock.install();
    let asked = 0;
    await page.route(API, route => { asked += 1; return route.continue(); });
    await page.goto(base);
    await page.waitForSelector('g.node');
    const hide = hidden => page.evaluate(value => {
      window.isHidden = value;
      document.dispatchEvent(new Event('visibilitychange', { bubbles: true }));
    }, hidden);
    await page.clock.runFor(61_000);
    await until(() => asked >= 2);
    check('refreshes while visible', asked === 2, `${asked}`);
    await hide(true);
    await page.clock.runFor(300_000);
    await sleep(300);
    check('stops when hidden', asked === 2, `${asked}`);
    await hide(false);
    await until(() => asked >= 3);
    check('refreshes when shown again', asked === 3, `${asked}`);
  },

  async problems(open) {
    const page = await open(phone, { expectErrors: true });
    const fail = (status, detail) => route => route.fulfill({ status, json: { detail } });
    await page.route(API, fail(503, 'Hacker News could not be reached.'));
    await page.goto(base);
    await page.waitForSelector('.notice');
    check('are explained in the words of the server', (await page.locator('.notice').innerText()).includes('Hacker News could not be reached.'));
    check('end the loading message', !(await page.locator('main').innerText()).includes('Loading'));

    let release;
    const released = new Promise(resolve => { release = resolve; });
    await page.unroute(API);
    await page.route(API, async route => { await released; await route.continue(); });
    const retry = page.locator('#retry');
    await retry.focus();
    await page.keyboard.press('Enter');
    await until(async () => await retry.innerText() === 'Trying…');
    check('"Try again" shows that it works', await retry.innerText() === 'Trying…');
    release();
    await page.waitForSelector('.card');
    await until(async () => await focused(page) === 'title');
    check('go away after a retry', await page.locator('.notice').count() === 0);
    check('the focus moves to the title', await focused(page) === 'title');

    await page.unroute(API);
    await page.route(API, fail(429, 'Too many requests.'));
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange', { bubbles: true })));
    await page.waitForSelector('.notice');
    check('leave the last data in place', await page.locator('.card').count() === 10);
  },

  async 'an outdated page'(open) {
    const logged = [];
    const page = await open(desktop, { expectErrors: true });
    page.on('console', message => logged.push(message.text()));
    await page.route(API, edited(json => { delete json.nodes; }));
    await page.goto(base);
    const reload = page.getByRole('button', { name: 'Reload the page' });
    await reload.waitFor();
    check('logs the reason', logged.some(text => text.includes('nodes')), logged.join(' | '));
    await page.unroute(API);
    await reload.click();
    await page.waitForSelector('g.node');
    check('works after its reload button', await page.locator('.notice').count() === 0);
  },

  async 'an app that cannot start'(open) {
    const page = await open(desktop, { expectErrors: true });
    await page.route('**/*.wasm', route => route.abort());
    await page.goto(base);
    const message = page.locator('#fallback');
    check('is not announced too early', !(await message.isVisible()));
    await message.waitFor({ state: 'visible', timeout: 15_000 });
    check('is explained after some seconds', true);
  },
};

async function main() {
  const { CHROME } = process.env;
  const browser = await chromium.launch({
    ...(CHROME ? { executablePath: CHROME } : { channel: 'chrome' }),
    args: ['--no-sandbox'],
  });
  // Independent pages, so all can run at once.
  await Promise.all(Object.entries(checks).map(async ([group, run]) => {
    const open = async (options, { expectErrors = false } = {}) => {
      const context = await browser.newContext(options);
      context.setDefaultTimeout(20_000);
      const page = await context.newPage();
      if (!expectErrors) {
        page.on('pageerror', error => errors.push(`${group}: ${error.message}`));
        page.on('console', message => message.type() === 'error' && errors.push(`${group}: ${message.text()}`));
      }
      return page;
    };
    try {
      await run(open);
    } catch (error) {
      check(group, false, error.message);
    }
  }));
  check('no errors in the console', errors.length === 0, errors.join(' | '));
  await browser.close();
  console.log(failed ? `${failed} failed` : 'all passed');
  process.exit(failed ? 1 : 0);
}

main().catch(error => {
  console.error(error);
  process.exit(1);
});
