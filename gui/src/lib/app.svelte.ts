import {
  api,
  errorMessage,
  isTauri,
  type AccountDto,
  type CheckRunDto,
  type CheckState,
  type LlmSettings,
  type PrDetailDto,
  type PrDto,
  type RepoDto,
  type RunOutputDto
} from './api';
import { loadLlmSettings, saveLlmSettings as persistLlmSettings } from './api';

function fakeDetail(pr: PrDto, runs: CheckRunDto[]): PrDetailDto {
  const failed = runs.filter((r) => r.state === 'failure').length;
  const pending = runs.filter((r) => r.state === 'pending').length;
  const succeeded = runs.filter((r) => r.state === 'success').length;
  const state: CheckState =
    failed > 0 ? 'failure' : pending > 0 ? 'pending' : succeeded === runs.length && runs.length > 0 ? 'success' : 'unknown';

  return {
    number: pr.number,
    title: pr.title,
    body: `Demo content for #${pr.number} in ${pr.headRef} → ${pr.baseRef}.\n\nThis detail view is synthetic because the app is running outside Tauri. In the real app this body and these check runs come from GitHub.`,
    author: pr.author,
    draft: pr.draft,
    mergeable: pr.mergeable,
    mergeableState: pr.mergeable === false ? 'dirty' : pr.mergeable === true ? 'clean' : 'unknown',
    additions: pr.additions,
    deletions: pr.deletions,
    changedFiles: pr.changedFiles,
    url: pr.url,
    createdAt: pr.updatedAt,
    updatedAt: pr.updatedAt,
    labels: pr.labels,
    headRef: pr.headRef,
    baseRef: pr.baseRef,
    headSha: 'demo000000000000000000000000000000000000',
    checks: {
      state,
      total: runs.length,
      succeeded,
      failed,
      pending,
      source: 'demo'
    },
    checkRuns: runs
  };
}

function demoPrs(repo: string): PrDto[] {
  const [owner, name] = repo.split('/');
  const base: PrDto = {
    number: 0,
    title: 'demo',
    author: 'someone',
    draft: false,
    mergeable: true,
    labels: [],
    additions: 120,
    deletions: 40,
    changedFiles: 6,
    checks: 'success',
    headRef: 'feature/x',
    baseRef: 'main',
    url: `https://github.com/${owner}/${name}/pulls`,
    updatedAt: new Date(Date.now() - 1000 * 60 * 60 * 3).toISOString()
  };

  if (name.includes('Valkyrie')) {
    return [
      {
        ...base,
        number: 118,
        title: 'Split-pane terminal resize handling',
        author: 'mwbreur',
        additions: 320,
        deletions: 44,
        changedFiles: 11,
        labels: [{ name: 'ui', color: '1d76db' }],
        checks: 'success'
      },
      {
        ...base,
        number: 117,
        title: 'Fix container logs when a container is removed',
        author: 'contributor',
        additions: 64,
        deletions: 18,
        changedFiles: 3,
        checks: 'failure',
        updatedAt: new Date(Date.now() - 1000 * 60 * 60 * 8).toISOString()
      }
    ];
  }

  return [
    {
      ...base,
      number: 42,
      title: 'Fix apsis check caching when config changes',
      author: 'mwbreur',
      additions: 210,
      deletions: 8,
      changedFiles: 9,
      labels: [{ name: 'bug', color: 'd73a4a' }],
      checks: 'success',
      updatedAt: new Date(Date.now() - 1000 * 60 * 12).toISOString()
    },
    {
      ...base,
      number: 41,
      title: 'Add dry-run panel to the console',
      author: 'mwbreur',
      additions: 640,
      deletions: 12,
      changedFiles: 18,
      draft: true,
      labels: [
        { name: 'enhancement', color: 'a2eeef' },
        { name: 'ui', color: '1d76db' }
      ],
      checks: 'pending',
      updatedAt: new Date(Date.now() - 1000 * 60 * 90).toISOString()
    },
    {
      ...base,
      number: 40,
      title: 'Bump dependencies and tidy lint noise',
      author: 'dependabot[bot]',
      additions: 96,
      deletions: 200,
      changedFiles: 24,
      labels: [{ name: 'dependencies', color: '0366d6' }],
      checks: 'failure',
      updatedAt: new Date(Date.now() - 1000 * 60 * 60 * 26).toISOString()
    },
    {
      ...base,
      number: 39,
      title: 'Docs: explain the two-workflow split',
      author: 'contributor',
      additions: 42,
      deletions: 4,
      changedFiles: 2,
      labels: [],
      checks: 'neutral',
      updatedAt: new Date(Date.now() - 1000 * 60 * 60 * 60).toISOString()
    }
  ];
}

class AppState {
  account = $state<AccountDto | null>(null);
  repos = $state<RepoDto[]>([]);
  repoQuery = $state('');
  selectedRepo = $state<string | null>(null);
  prs = $state<PrDto[]>([]);
  prsLoading = $state(false);
  prsError = $state<string | null>(null);
  selectedNumber = $state<number | null>(null);
  detail = $state<PrDetailDto | null>(null);
  detailLoading = $state(false);
  detailError = $state<string | null>(null);
  workspace = $state('');
  engine = $state('apsis');
  engineArgsText = $state('');
  engineLocating = $state(false);
  engineError = $state<string | null>(null);
  llmSettings = $state<LlmSettings>(loadLlmSettings());
  llmApiKey = $state('');
  llmApiKeySaved = $state(false);
  llmSettingsSaved = $state(false);
  settingsError = $state<string | null>(null);
  dryRunRunning = $state(false);
  dryRunOutput = $state<RunOutputDto | null>(null);
  dryRunError = $state<string | null>(null);
  llmTestRunning = $state(false);
  llmTestOutput = $state<RunOutputDto | null>(null);
  llmTestError = $state<string | null>(null);
  checkRepoRunning = $state(false);
  checkRepoOutput = $state<RunOutputDto | null>(null);
  checkRepoError = $state<string | null>(null);
  repoLimit = $state('20');
  busy = $state(false);
  error = $state<string | null>(null);
  demo = $state(false);

  get filteredRepos(): RepoDto[] {
    const q = this.repoQuery.trim().toLowerCase();
    if (!q) return this.repos;
    return this.repos.filter(
      (repo) =>
        repo.nameWithOwner.toLowerCase().includes(q) ||
        (repo.description ?? '').toLowerCase().includes(q)
    );
  }

  async init(): Promise<void> {
    this.error = null;
    this.llmSettings = loadLlmSettings();
    if (isTauri()) {
      try {
        this.llmApiKeySaved = await api.hasLlmApiKey();
      } catch {
        this.llmApiKeySaved = false;
      }
    }

    if (!isTauri()) {
      this.demo = true;
      this.account = { login: 'demo' };
      this.repos = [
        {
          nameWithOwner: 'mwbreur/apsis',
          name: 'apsis',
          private: false,
          stars: 12,
          updatedAt: new Date(Date.now() - 1000 * 60 * 60 * 5).toISOString(),
          defaultBranch: 'main',
          description: 'Apsis Console demo: Apsis pre-reviews GitHub pull requests.',
        },
        {
          nameWithOwner: 'mwbreur/ValkyrieSSH',
          name: 'ValkyrieSSH',
          private: false,
          stars: 340,
          updatedAt: new Date(Date.now() - 1000 * 60 * 60 * 24).toISOString(),
          defaultBranch: 'main',
          description: 'SSH client and server manager with a Tauri GUI.'
        },
        {
          nameWithOwner: 'mwbreur/omnyssh',
          name: 'omnyssh',
          private: false,
          stars: 210,
          updatedAt: new Date(Date.now() - 1000 * 60 * 60 * 60 * 5).toISOString(),
          defaultBranch: 'main',
          description: 'Upstream SSH client (Apache-2.0).'
        }
      ];
      await this.selectRepo('mwbreur/apsis');
      return;
    }

    try {
      if (await api.hasToken()) {
        this.account = await api.whoami();
        this.repos = await api.repos();
        if (this.repos[0]) {
          await this.selectRepo(this.repos[0].nameWithOwner);
        }
      }
    } catch (err) {
      this.error = errorMessage(err);
    }
  }

  async connect(token: string): Promise<void> {
    this.busy = true;
    this.error = null;
    try {
      this.account = await api.saveToken(token);
      this.repos = await api.repos();
      this.demo = false;
      if (this.repos[0]) {
        await this.selectRepo(this.repos[0].nameWithOwner);
      }
    } catch (err) {
      this.account = null;
      this.error = errorMessage(err);
    } finally {
      this.busy = false;
    }
  }

  async selectRepo(repo: string): Promise<void> {
    this.selectedRepo = repo;
    this.prs = [];
    this.selectedNumber = null;
    this.detail = null;
    this.prsLoading = true;
    this.prsError = null;

    if (this.demo) {
      this.prs = demoPrs(repo);
      this.prsLoading = false;
      return;
    }

    try {
      const [owner, name] = repo.split('/');
      this.prs = await api.prs(owner, name);
    } catch (err) {
      this.prsError = errorMessage(err);
    } finally {
      this.prsLoading = false;
    }
  }

  async selectPr(pr: PrDto): Promise<void> {
    this.selectedNumber = pr.number;
    this.detail = null;
    this.detailLoading = true;
    this.detailError = null;
    this.dryRunOutput = null;
    this.dryRunError = null;

    if (this.demo) {
      this.detail = fakeDetail(pr, demoRunsFor(pr));
      this.detailLoading = false;
      return;
    }

    try {
      const [owner, name] = (this.selectedRepo ?? '').split('/');
      this.detail = await api.pr(owner, name, pr.number);
    } catch (err) {
      this.detailError = errorMessage(err);
    } finally {
      this.detailLoading = false;
    }
  }

  saveLlmSettings(): void {
    persistLlmSettings(this.llmSettings);
    this.llmSettingsSaved = true;
    this.settingsError = null;
  }

  async saveLlmApiKey(): Promise<void> {
    this.settingsError = null;
    const key = this.llmApiKey.trim();
    if (!key) {
      this.settingsError = 'Paste an API key to save.';
      return;
    }
    if (!isTauri()) {
      this.llmApiKeySaved = true;
      this.llmApiKey = '';
      return;
    }
    try {
      await api.saveLlmApiKey(key);
      this.llmApiKeySaved = true;
      this.llmApiKey = '';
    } catch (err) {
      this.settingsError = errorMessage(err);
    }
  }

  async clearLlmApiKey(): Promise<void> {
    this.settingsError = null;
    if (!isTauri()) {
      this.llmApiKey = '';
      this.llmApiKeySaved = false;
      return;
    }
    try {
      await api.clearLlmApiKey();
      this.llmApiKey = '';
      this.llmApiKeySaved = false;
    } catch (err) {
      this.settingsError = errorMessage(err);
    }
  }

  async runDryRun(): Promise<void> {
    if (this.selectedNumber === null || this.selectedRepo === null) return;

    const temperature = this.llmSettings.temperature.trim();
    if (temperature && !Number.isFinite(Number(temperature))) {
      this.dryRunError = 'Temperature must be a number.';
      return;
    }
    if (this.llmApiKey.trim() && !this.demo) {
      try {
        await api.saveLlmApiKey(this.llmApiKey.trim());
        this.llmApiKeySaved = true;
      } catch (err) {
        this.dryRunError = errorMessage(err);
        return;
      }
    }
    persistLlmSettings(this.llmSettings);
    this.llmSettingsSaved = true;

    this.dryRunRunning = true;
    this.dryRunError = null;
    this.dryRunOutput = null;

    if (this.demo) {
      this.dryRunOutput = {
        exitCode: 0,
        stdout: `Demo mode: the engine was not invoked.\n\nIn the real app this is the output of:\n  apsis --dry-run review ${this.selectedRepo} ${this.selectedNumber}\n\nThe text is the dry-run summary Apsis would post, or a "waiting for lint results" message when analysis has not run.`,
        stderr: ''
      };
      this.dryRunRunning = false;
      return;
    }

    try {
      const [owner, name] = this.selectedRepo.split('/');
      const engineArgs = this.engineArgsText.trim()
        ? this.engineArgsText.trim().split(/\s+/)
        : [];
      this.dryRunOutput = await api.dryRun(
        `${owner}/${name}`,
        this.selectedNumber,
        this.workspace.trim() || null,
        this.engine.trim() || 'apsis',
        engineArgs,
        this.llmSettings
      );
    } catch (err) {
      this.dryRunError = errorMessage(err);
    } finally {
      this.dryRunRunning = false;
    }
  }

  async openDetail(url: string): Promise<void> {
    if (isTauri()) {
      try {
        await api.openExternal(url);
      } catch (err) {
        this.error = errorMessage(err);
      }
      return;
    }
    window.open(url, '_blank', 'noopener,noreferrer');
  }

  async locateEngine(): Promise<void> {
    if (!isTauri()) {
      this.engineError = 'Demo mode: engine detection needs the desktop app.';
      return;
    }
    this.engineLocating = true;
    this.engineError = null;
    try {
      this.engine = await api.locateEngine(this.engine.trim() || 'apsis');
    } catch (err) {
      this.engineError = errorMessage(err);
    } finally {
      this.engineLocating = false;
    }
  }

  async testLlmConnection(): Promise<void> {
    if (!isTauri()) {
      this.llmTestError = 'Demo mode: the LLM connection test needs the desktop engine.';
      return;
    }
    const temperature = this.llmSettings.temperature.trim();
    if (temperature && !Number.isFinite(Number(temperature))) {
      this.llmTestError = 'Temperature must be a number.';
      return;
    }
    if (this.llmApiKey.trim()) {
      try {
        await api.saveLlmApiKey(this.llmApiKey.trim());
        this.llmApiKeySaved = true;
      } catch (err) {
        this.llmTestError = errorMessage(err);
        return;
      }
    }
    persistLlmSettings(this.llmSettings);
    this.llmSettingsSaved = true;

    this.llmTestRunning = true;
    this.llmTestError = null;
    this.llmTestOutput = null;
    try {
      const engineArgs = this.engineArgsText.trim()
        ? this.engineArgsText.trim().split(/\s+/)
        : [];
      this.llmTestOutput = await api.testLlmConnection(
        this.engine.trim() || 'apsis',
        engineArgs,
        this.llmSettings
      );
    } catch (err) {
      this.llmTestError = errorMessage(err);
    } finally {
      this.llmTestRunning = false;
    }
  }

  async checkRepository(): Promise<void> {
    if (!this.selectedRepo) {
      this.checkRepoError = 'Select a repository first.';
      return;
    }
    if (!isTauri()) {
      this.checkRepoOutput = {
        exitCode: 0,
        stdout: `Demo mode: the repository check needs the desktop engine.\n\nIn the real app this runs:\n  apsis --dry-run sweep ${this.selectedRepo} --limit ${this.repoLimit || 20}\n\nIt reviews open pull requests with the configured LLM and reports findings without writing to GitHub.`,
        stderr: ''
      };
      return;
    }
    const temperature = this.llmSettings.temperature.trim();
    if (temperature && !Number.isFinite(Number(temperature))) {
      this.checkRepoError = 'Temperature must be a number.';
      return;
    }
    if (this.llmApiKey.trim()) {
      try {
        await api.saveLlmApiKey(this.llmApiKey.trim());
        this.llmApiKeySaved = true;
      } catch (err) {
        this.checkRepoError = errorMessage(err);
        return;
      }
    }
    persistLlmSettings(this.llmSettings);
    this.llmSettingsSaved = true;

    const parsedLimit = Number(this.repoLimit);
    const limit =
      Number.isFinite(parsedLimit) && parsedLimit >= 1 ? Math.min(100, Math.floor(parsedLimit)) : 20;

    this.checkRepoRunning = true;
    this.checkRepoError = null;
    this.checkRepoOutput = null;
    try {
      const [owner, name] = this.selectedRepo.split('/');
      const engineArgs = this.engineArgsText.trim()
        ? this.engineArgsText.trim().split(/\s+/)
        : [];
      this.checkRepoOutput = await api.sweep(
        `${owner}/${name}`,
        limit,
        this.workspace.trim() || null,
        this.engine.trim() || 'apsis',
        engineArgs,
        this.llmSettings
      );
    } catch (err) {
      this.checkRepoError = errorMessage(err);
    } finally {
      this.checkRepoRunning = false;
    }
  }

  async logout(): Promise<void> {
    this.error = null;
    if (isTauri()) {
      try {
        await api.clearToken();
      } catch (err) {
        this.error = errorMessage(err);
      }
    }
    this.account = null;
    this.repos = [];
    this.prs = [];
    this.detail = null;
    this.selectedNumber = null;
    this.selectedRepo = null;
    this.demo = false;
  }
}

function demoRunsFor(pr: PrDto): CheckRunDto[] {
  const state = pr.checks;
  const run = (name: string, kind: 'check' | 'status', value: CheckState): CheckRunDto => ({
    name,
    kind,
    state: value,
    url: pr.url
  });

  switch (state) {
    case 'success':
      return [run('ci', 'check', 'success'), run('lint', 'check', 'success'), run('pre-review', 'status', 'success')];
    case 'failure':
      return [run('ci', 'check', 'failure'), run('lint', 'check', 'success'), run('pre-review', 'status', 'failure')];
    case 'pending':
      return [run('ci', 'check', 'pending'), run('lint', 'check', 'pending'), run('pre-review', 'status', 'pending')];
    default:
      return [run('ci', 'check', 'unknown'), run('lint', 'check', 'unknown'), run('pre-review', 'status', 'unknown')];
  }
}

export const app = new AppState();
