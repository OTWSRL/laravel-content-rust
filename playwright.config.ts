import { defineConfig } from '@playwright/test';

/** The test accounts' password. It exists only in the throwaway database e2e/serve.sh creates. */
export const PASSWORD = 'e2e-only-password-1';

/**
 * The tests run in Chromium, and with E2E_ENGINES=all in Firefox and in WebKit too, as ./test-all.sh runs them.
 * E2E_FIREFOX names a Firefox to start when the installed build isn't the one this version of Playwright looks for.
 */
const others =
    process.env.E2E_ENGINES === 'all'
        ? [
              {
                  name: 'firefox',
                  use: {
                      browserName: 'firefox' as const,
                      launchOptions: process.env.E2E_FIREFOX ? { executablePath: process.env.E2E_FIREFOX } : {},
                  },
              },
              { name: 'webkit', use: { browserName: 'webkit' as const } },
          ]
        : [];

const engines = [{ name: 'chromium', use: { browserName: 'chromium' as const } }, ...others];

// Where e2e/serve.sh starts the example site: with pages of its own, and with a theme that draws them.
const OWN_PAGES = 'http://127.0.0.1:8771';
const THEMED = 'http://127.0.0.1:8775';

const started = (command: string, address: string, env: Record<string, string> = {}) => ({
    command,
    url: `${address}/admin/login`,
    reuseExistingServer: false,
    timeout: 900_000,
    env: { E2E_PASSWORD: PASSWORD, ...env },
});

export default defineConfig({
    testDir: 'e2e',
    workers: 1,
    reporter: 'list',
    timeout: 90_000,
    expect: { timeout: 15_000 },
    use: {
        // On GitHub nobody can look at the browser: what a failed test did and saw is kept with the run.
        trace: process.env.CI ? 'retain-on-failure' : 'off',
    },
    projects: engines.flatMap(({ name, use }) => [
        { name, testIgnore: 'themed/**', use: { ...use, baseURL: OWN_PAGES } },
        { name: `${name}-themed`, testMatch: 'themed/**', use: { ...use, baseURL: THEMED } },
    ]),
    webServer: [
        started('./e2e/serve.sh', OWN_PAGES),
        // What the theme draws is kept, as visitors get it.
        started('./e2e/serve.sh themed', THEMED, { E2E_KEEP_PAGES: '1' }),
    ],
});
