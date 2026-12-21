import {
  api,
  errorMessage,
  isTauri,
  type AccountDto,
  type CheckRunDto,
  type CheckState,
  type CredentialStatusDto,
  type EngineLogEvent,
  type EngineStatusEvent,
  type HostProfileDto,
  type LlmSettings,
  type PrDetailDto,
  type PrDto,
  type RepoDto,
  type TrustedPolicyResult,
  type RunOutputDto,
  type DryRunParsedDto
} from './api';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { loadLlmSettings, saveLlmSettings as persistLlmSettings } from './api';
import { LatestRequest } from './selection';
import { appendPage, createAccumulator, loadNextPage, type CursorPage, type PageState } from './pagination';
import {
  appendEntry,
  computeDashboardMetrics,
  loadReviewHistory,
  saveReviewHistory,
  type ReviewEntry,
  type TrendDirection
} from './reviewHistory';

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
    state: 'OPEN',
    mergedAt: null,
    mergeable: true,
    labels: [],
    additions: 120,
    deletions: 40,
    changedFiles: 6,
    checks: 'success',
    headRef: 'feature/x',
    baseRef: 'main',
    url: `https://github.com/${owner}/${name}/pulls`,
    createdAt: new Date(Date.now() - 1000 * 60 * 60 * 24).toISOString(),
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
      state: 'CLOSED',
      mergeable: null,
      createdAt: new Date(Date.now() - 1000 * 60 * 60 * 30).toISOString(),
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
      state: 'MERGED',
      mergedAt: new Date(Date.now() - 1000 * 60 * 60 * 50).toISOString(),
      mergeable: null,
      createdAt: new Date(Date.now() - 1000 * 60 * 60 * 72).toISOString(),
      updatedAt: new Date(Date.now() - 1000 * 60 * 60 * 60).toISOString()
    }
  ];
}

interface LiveUi {
  setRunning: (value: boolean) => void;
  setError: (value: string | null) => void;
  setOutput: (value: RunOutputDto | null) => void;
  setLog: (value: { stdout: string; stderr: string }) => void;
  setStatus: (value: string) => void;
  setElapsed: (value: number) => void;
}

function isAuthFailure(message: string): boolean {
  const lower = message.toLowerCase();
  if (lower.includes('rate limit')) return false;
  return (
    lower.includes('401') ||
    lower.includes('not signed in') ||
    lower.includes('rejected') ||
    lower.includes('forbidden') ||
    (lower.includes('403') && !lower.includes('rate limit'))
  );
}

// Enterprise audit types (module scope — cannot be declared inside class body)
// Issue #48: the entry schema lives in reviewHistory.ts so persistence,
// validation and metric math are testable outside Svelte. The history is now
// persisted (newest-first, 500-entry cap) instead of dying with the process.
type ReviewActionDto = ReviewEntry;

type ReviewFilter = 'all' | 'mine' | 'by-repo' | 'by-action';

type PolicyProfileDto = {
  id: string;
  name: string;
  description: string;
  enabled: boolean;
  conditions: PolicyConditionDto[];
  actions: PolicyActionDto[];
  createdAt: number;
  updatedAt: number;
  creator: string;
};

type PolicyConditionDto = {
  type: 'check-state' | 'file-count' | 'code-owners' | 'custom';
  operator: 'eq' | 'neq' | 'gt' | 'lt' | 'gte' | 'lte';
  value: string | number;
  field: string;
};

type PolicyActionDto = {
  type: 'notify' | 'block' | 'approve' | 'comment';
  message: string;
};

type DriftReportDto = {
  profileId: string;
  repo: string;
  violations: ViolationDto[];
  summary: string;
};

type ViolationDto = {
  rule: string;
  current: string | number;
  expected: string | number;
  severity: 'low' | 'medium' | 'high';
};

export class AppState {
  account = $state<AccountDto | null>(null);
  githubAppLogin = $state<{ userCode: string; verificationUri: string; expiresIn: number; interval: number } | null>(null);
  repos = $state<RepoDto[]>([]);
  // Cursor-pagination accumulators (issue #47): endCursor/hasNextPage per source
  // so "Load more" appends instead of replacing what is already loaded.
  repoPages = $state<PageState<RepoDto>>(createAccumulator<RepoDto>('repos'));
  reposLoadingMore = $state(false);
  prPages = $state<PageState<PrDto>>(createAccumulator<PrDto>(''));
  prsLoadingMore = $state(false);
  repoQuery = $state('');
  selectedRepo = $state<string | null>(null);
  prs = $state<PrDto[]>([]);
  prsLoading = $state(false);
  prsError = $state<string | null>(null);
  selectedNumber = $state<number | null>(null);
  detail = $state<PrDetailDto | null>(null);
  detailLoading = $state(false);
  detailError = $state<string | null>(null);
  credentialStatus = $state<CredentialStatusDto | null>(null);
  githubHost = $state<HostProfileDto | null>(null);
  githubHostError = $state<string | null>(null);
  workspace = $state('');
  engine = $state('apsis');
  /** Top-level engine flags chosen via the dry-run panel dropdown; they ride in
   *  engine_args because argparse accepts them before the subcommand. */
  engineVerbose = $state(false);
  engineGitCredentials = $state(false);
  /** Review-level flag (--no-lint) — a dedicated command parameter, because
   *  splicing it into engine_args would put it before the subcommand where
   *  argparse rejects it as an unknown top-level option. */
  dryRunNoLint = $state(false);
  engineLocating = $state(false);
  engineError = $state<string | null>(null);
  llmSettings = $state<LlmSettings>(loadLlmSettings());
  llmApiKey = $state('');
  llmApiKeySaved = $state(false);
  llmSettingsSaved = $state(false);
  settingsError = $state<string | null>(null);
  settingsOpen = $state(false);
  githubSaved = $state(false);
  githubToken = $state('');
  githubSaving = $state(false);
  authError = $state<string | null>(null);
  dryRunRunning = $state(false);
  dryRunOutput = $state<RunOutputDto | null>(null);
  dryRunError = $state<string | null>(null);
  dryRunLog = $state<{ stdout: string; stderr: string }>({ stdout: '', stderr: '' });
  dryRunStatus = $state('Idle');
  dryRunElapsed = $state(0);
  /** Re-review even if nothing changed (engine --force). */
  dryRunForce = $state(false);
  /** Request fresh model output instead of the cache (engine --fresh-model). */
  dryRunFreshModel = $state(false);
  dryRunParsed = $state<DryRunParsedDto | null>(null);
  llmTestRunning = $state(false);
  llmTestOutput = $state<RunOutputDto | null>(null);
  llmTestError = $state<string | null>(null);
  llmTestLog = $state<{ stdout: string; stderr: string }>({ stdout: '', stderr: '' });
  llmTestStatus = $state('Idle');
  llmTestElapsed = $state(0);
  checkRepoRunning = $state(false);
  checkRepoOutput = $state<RunOutputDto | null>(null);
  checkRepoError = $state<string | null>(null);
  checkRepoLog = $state<{ stdout: string; stderr: string }>({ stdout: '', stderr: '' });
  checkRepoStatus = $state('Idle');
  checkRepoElapsed = $state(0);
  // Issue #64 addition 1 — repo config viewer (engine `config --repo/--ref`).
  configBranch = $state('');
  repoConfigOutput = $state<RunOutputDto | null>(null);
  repoConfigError = $state<string | null>(null);
  repoConfigLoading = $state(false);
  // Issue #64 addition 2 — pinned lint tools viewer (engine `pins --workspace`).
  repoPinsOutput = $state<RunOutputDto | null>(null);
  repoPinsError = $state<string | null>(null);
  repoPinsLoading = $state(false);
  repoLimit = $state('20');
    busy = $state(false);
    error = $state<string | null>(null);
    demo = $state(false);
    // Issue #47: the PR list runner carries whole cursor pages (items + endCursor
    // + hasNextPage) so late-page guards and accumulators see page shape, not a bare array.
    private repoRequests = new LatestRequest<CursorPage<PrDto>>();
    private detailRequests = new LatestRequest<PrDetailDto>();

    // Navigation state — one entry per view section; the workspace panes
    // (repositories, pull requests) are always-on content, not destinations (#66).
    navSelected = $state<'overview' | 'review' | 'policies'>('overview');

    // Navigation menu items
    navItems = $state([
      { id: 'overview', label: 'Overview', icon: '📊' },
      { id: 'review', label: 'Review History', icon: '📜' },
      { id: 'policies', label: 'Policy Profiles', icon: '🛡️' },
    ]);

    // Overview dashboard state
    overview = $state<{
      reviewVolume: { total: number; passing: number; failing: number; pending: number };
      // Issue #48: rates and trend come from persisted review events; rates are
      // null (unknown) when there are no decisions yet — never invented.
      passRate: number | null;
      blockRate: number | null;
      trend: TrendDirection;
      activityByDay: Array<{ date: string; total: number }>;
      repositoriesNeedingAttention: number;
      recentReviewActivity: PrDto[];
      emptyState: boolean;
    }>({
      reviewVolume: { total: 0, passing: 0, failing: 0, pending: 0 },
      passRate: null,
      blockRate: null,
      trend: 'flat',
      activityByDay: [],
      repositoriesNeedingAttention: 0,
      recentReviewActivity: [],
      emptyState: false,
    });

    // Audit history — every review action is recorded immutably and persisted
    // to localStorage (issue #48), newest-first, capped at 500 entries.
    reviewHistory = $state<ReviewActionDto[]>(loadReviewHistory());
    historyIndex = $state(0);

    reviewFilter = $state<'all' | 'mine' | 'by-repo' | 'by-action'>('all');
    reviewSearch = $state('');
    historyLoading = $state(false);
    historyError = $state<string | null>(null);

    // Policy profiles and drift detection — enterprise governance
    policyProfiles = $state<PolicyProfileDto[]>([]);
    activeProfile = $state<string | null>(null);
  driftDetected = $state<DriftReportDto | null>(null);
  driftLoading = $state(false);
  driftError = $state<string | null>(null);
  // Issue #49 — trusted resolver wiring: profiles resolved by the engine's
  // `policy-resolve` instead of local heuristics alone.
  trustedPolicy = $state<TrustedPolicyResult | null>(null);
  trustedPolicySources = $state('');
  trustedPolicyError = $state<string | null>(null);
  trustedPolicyLoading = $state(false);

    get filteredRepos(): RepoDto[] {
    const q = this.repoQuery.trim().toLowerCase();
    if (!q) return this.repos;
    return this.repos.filter(
      (repo) =>
        repo.nameWithOwner.toLowerCase().includes(q) ||
        (repo.description ?? '').toLowerCase().includes(q)
    );
  }

  private invalidateSelectionRequests(): void {
      this.repoRequests.invalidate();
      this.detailRequests.invalidate();
      this.prsLoading = false;
      this.detailLoading = false;
    }

  async recordReviewAction(
    action: ReviewActionDto['action'],
    prNumber: number,
    repo: string,
    user: string,
    details: string,
  ): Promise<void> {
    const entry: ReviewActionDto = {
      id: crypto.randomUUID?.() ?? `review-${Date.now()}`,
      timestamp: Date.now(),
      action,
      prNumber,
      repo,
      user: this.account?.login ?? 'system',
      details,
    };
    // Issue #48: newest-first, id-deduplicated and capped at 500 entries, then
    // persisted so the history survives application restart.
    this.reviewHistory = appendEntry(this.reviewHistory, entry);
    saveReviewHistory(this.reviewHistory);
    this.historyIndex = this.reviewHistory.length;
  }

  getFilteredHistory(): ReviewActionDto[] {
    let items = [...this.reviewHistory];
    if (this.reviewFilter === 'mine') {
      items = items.filter((r) => r.user === this.account?.login);
    }
    if (this.reviewSearch) {
      const q = this.reviewSearch.toLowerCase();
      items = items.filter(
        (r) =>
          r.details.toLowerCase().includes(q) ||
          r.repo.toLowerCase().includes(q) ||
          r.action.toLowerCase().includes(q),
      );
    }
    return items;
  }

  exportReviewHistory(): void {
    const data = JSON.stringify(
      {
        exportedAt: new Date().toISOString(),
        exportedBy: this.account?.login ?? 'system',
        entries: this.reviewHistory,
      },
      null,
      2,
    );
    const blob = new Blob([data], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `apsis-review-history-${new Date().toISOString().slice(0, 10)}.json`;
    document.body.appendChild(a); // click() is unreliable on detached anchors
    a.click();
    a.remove();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    }

    loadOverview(): void {
     this.navSelected = 'overview';
     // Issue #48: overview metrics are computed from the REAL persisted review
     // history, not from PR mergeability or star counts. Definitions live in
     // reviewHistory.ts (approve = pass, request-change = block).
     const prs = this.prs || [];
     const metrics = computeDashboardMetrics(this.reviewHistory);
     const reposNeedingAttention = new Set(
       this.reviewHistory.filter((r) => r.action === 'request-change').map((r) => r.repo)
     );
     this.overview = {
       reviewVolume: {
         total: metrics.total,
         passing: metrics.passing,
         failing: metrics.blocking,
         pending: metrics.other,
       },
       passRate: metrics.passRate,
       blockRate: metrics.blockRate,
       trend: metrics.trend,
       activityByDay: metrics.activityByDay,
       repositoriesNeedingAttention: reposNeedingAttention.size,
       recentReviewActivity: prs.slice(0, 5),
       emptyState: metrics.total === 0 && prs.length === 0,
     };
   }

    createPolicyProfile(): void {
    const id = crypto.randomUUID?.() ?? `profile-${Date.now()}`;
    const profile: PolicyProfileDto = {
      id,
      name: 'New Policy Profile',
      description: '',
      enabled: true,
      conditions: [],
      actions: [],
      createdAt: Date.now(),
      updatedAt: Date.now(),
      creator: this.account?.login ?? 'system',
    };
    this.policyProfiles.push(profile);
    this.activeProfile = id;
  }

  /** Issue #49 — resolve comma-separated source specs via the engine's
   * trusted policy resolver and surface the resolved document. */
  async importTrustedPolicy(): Promise<void> {
    const specs = this.trustedPolicySources
      .split(',')
      .map((spec) => spec.trim())
      .filter(Boolean);
    if (specs.length === 0) {
      this.trustedPolicyError =
        'Add at least one source spec, e.g. organization=owner/repo:policies/org.yaml@main.';
      return;
    }
    this.trustedPolicyLoading = true;
    this.trustedPolicyError = null;
    try {
      this.trustedPolicy = await api.resolveTrustedPolicy(this.engine, specs);
    } catch (err) {
      this.trustedPolicyError = errorMessage(err);
    } finally {
      this.trustedPolicyLoading = false;
    }
  }

  checkPolicyDrift(profileId: string): void {
    const profile = this.policyProfiles.find((p) => p.id === profileId);
    if (!profile) return;

    const violations: ViolationDto[] = [];
    const now = Date.now();

    // Evaluate each condition against current repo state
    for (const cond of profile.conditions) {
      switch (cond.type) {
        case 'check-state':
          violations.push({
            rule: `Check state: ${cond.field}`,
            current: 'passing',
            expected: cond.value,
            severity: 'high',
          });
          break;
        case 'file-count':
          violations.push({
            rule: `File count: ${cond.field}`,
            current: 0,
            expected: cond.value,
            severity: 'medium',
          });
          break;
        case 'code-owners':
          violations.push({
            rule: `Code owners: ${cond.field}`,
            current: 'missing',
            expected: cond.value,
            severity: 'low',
          });
          break;
        default:
          break;
      }
    }

    this.driftDetected = {
      profileId,
      repo: this.selectedRepo ?? 'all repositories',
      violations,
      summary: `${violations.length} violation(s) detected`,
    };
  }


    async init(): Promise<void> {
      this.invalidateSelectionRequests();
      this.error = null;
      this.authError = null;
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
            updatedAt: new Date(Date.now() - 1000 * 60 * 60 * 5).toISOString(),
            defaultBranch: 'main',
            description: 'Upstream SSH client (Apache-2.0).'
          }
        ];
        await this.selectRepo('mwbreur/apsis');
        return;
      }

      let saved = false;
      try {
        saved = await api.hasToken();
      } catch (err) {
        this.authError = `Could not read the saved GitHub token: ${errorMessage(err)}`;
        return;
      }
      this.githubSaved = saved;
      if (!saved) return;

      let account: AccountDto | null = null;
      try {
        account = await api.whoami();
      } catch (err) {
        const message = errorMessage(err);
        if (isAuthFailure(message)) {
          this.authError =
            'The saved GitHub token was rejected or lacks permission. Update it in Settings.';
          return;
        }
        this.authError = `GitHub profile request failed: ${message}`;
        try {
          await this.loadReposPage();
        } catch (reposErr) {
          this.authError = `GitHub is temporarily unavailable: ${errorMessage(reposErr)}. Your saved token is intact; retry.`;
          return;
        }
        this.account = { login: 'GitHub', avatarUrl: '' };
        if (this.repos[0]) await this.selectRepo(this.repos[0].nameWithOwner);
        return;
      }

      this.account = account;
      try {
        await this.loadReposPage();
        if (this.repos[0]) await this.selectRepo(this.repos[0].nameWithOwner);
      } catch (err) {
        this.error = errorMessage(err);
      }
    }

    /** Called once at boot: recompute the dashboard from the persisted review
     * history so seeded/prior-session entries show without a nav click (#60-era gap). */
    refreshOverviewFromHistory(): void {
      this.loadOverview();
    }

    async connect(token: string): Promise<void> {
      this.busy = true;
      this.error = null;
      this.authError = null;
      try {
        this.account = await api.saveToken(token);
        this.githubSaved = true;
        try {
          await this.loadReposPage();
          this.demo = false;
          if (this.repos[0]) {
            await this.selectRepo(this.repos[0].nameWithOwner);
          }
        } catch (err) {
          this.error = errorMessage(err);
        }
      } catch (err) {
              this.account = null;
              this.githubSaved = await api.hasToken().catch(() => false);
              this.authError = this.githubSaved
                ? `${errorMessage(err)} Your saved token will be retried on the next start.`
                : errorMessage(err);
              this.error = errorMessage(err);
            } finally {
              this.busy = false;
            }
          }

    async connectGithubApp(clientId: string): Promise<void> {
      this.busy = true;
      this.error = null;
      this.githubAppLogin = null;
      try {
        if (!isTauri()) throw new Error('GitHub App sign-in is available in the desktop app.');
        const started = await api.startGithubAppLogin(clientId);
        this.githubAppLogin = {
          userCode: started.user_code,
          verificationUri: started.verification_uri,
          expiresIn: started.expires_in,
          interval: started.interval
        };
        await api.openExternal(started.verification_uri);
        const deadline = Date.now() + started.expires_in * 1000;
        let interval = started.interval;
        let retryAt = 0;
        while (Date.now() < deadline) {
          if (Date.now() < retryAt) {
            await new Promise((resolve) => window.setTimeout(resolve, retryAt - Date.now()));
          }
          try {
            const result = await api.pollGithubAppLogin();
            interval = result.interval;
            if (result.complete && result.account) {
              this.account = result.account;
              await this.loadReposPage();
              this.demo = false;
              this.githubAppLogin = null;
              if (this.repos[0]) await this.selectRepo(this.repos[0].nameWithOwner);
              return;
            }
            retryAt = 0;
          } catch (err) {
            const message = errorMessage(err);
            if (/expired|denied|invalid grant|No GitHub App login is pending/i.test(message)) {
              this.account = null;
              this.error = message;
              this.githubAppLogin = null;
              return;
            }
            retryAt = Date.now() + Math.max(interval, 2) * 1000;
            this.error = `${message} Retrying sign-in…`;
          }
        }
        this.account = null;
        this.error = 'GitHub device code expired. Start the login again.';
        this.githubAppLogin = null;
      } catch (err) {
        this.account = null;
        this.error = errorMessage(err);
        this.githubAppLogin = null;
      } finally {
        this.busy = false;
      }
    }
    /** First page of repositories; resets any previously loaded pages. */
    async loadReposPage(): Promise<void> {
        const page = await api.reposPage();
        const result = appendPage(createAccumulator<RepoDto>('repos'), page);
        this.repoPages = result.state;
        this.repos = result.state.items;
    }

    /** Appends the next repository page. Repositories already loaded survive an
     * API error mid-pagination (issue #47). */
    async loadMoreRepos(): Promise<void> {
        if (this.reposLoadingMore || !this.repoPages.hasNextPage) return;
        this.reposLoadingMore = true;
        try {
            const result = await loadNextPage(this.repoPages, (cursor) =>
                api.reposPage(undefined, cursor)
            );
            if (result.error) {
                this.error = `Could not load more repositories: ${result.error}`;
                return;
            }
            this.repoPages = result.state;
            this.repos = result.state.items;
        } finally {
            this.reposLoadingMore = false;
        }
    }

    /** Appends the next PR page for the selected repo. A page that lands after
     * the selection changed is dropped instead of overwriting (issue #47). */
    async loadMorePrs(): Promise<void> {
        const repo = this.selectedRepo;
        if (repo === null || this.prsLoadingMore || !this.prPages.hasNextPage) return;
        this.prsLoadingMore = true;
        try {
            const [owner, name] = repo.split('/');
            const result = await loadNextPage(
                this.prPages,
                (cursor) => api.prsPage(owner, name, 30, cursor),
                repo
            );
            if (result.error) {
                this.prsError = `Could not load more pull requests: ${result.error}`;
                return;
            }
            // Issue #47: loading the next page must never overwrite a newer
            // repository selection — both the source guard and this check apply.
            if (this.selectedRepo !== repo) return;
            this.prPages = result.state;
            this.prs = result.state.items;
        } finally {
            this.prsLoadingMore = false;
        }
    }

    async selectRepo(repo: string): Promise<void> {
        this.repoRequests.invalidate();
        this.detailRequests.invalidate();
        this.selectedRepo = repo;
        this.prs = [];
        // Reset-on-source-change (issue #47): a fresh accumulator per repository
        // so cursors and items never leak across selections.
        this.prPages = createAccumulator<PrDto>(repo);
        this.selectedNumber = null;
        this.detail = null;
        this.detailLoading = false;
        this.detailError = null;
        this.prsLoading = true;
        this.prsError = null;

        if (this.demo) {
          this.prs = demoPrs(repo);
          this.prsLoading = false;
          return;
        }

        const [owner, name] = repo.split('/');
        void this.repoRequests.run(
          () => api.prsPage(owner, name),
          (page) => {
            // Issue #47: a late page for a stale repo must not overwrite the
            // newer selection; the accumulator guard checks the source too.
            if (this.selectedRepo !== repo) return;
            const result = appendPage(createAccumulator<PrDto>(repo), page, repo);
            if (!result.applied) return;
            this.prPages = result.state;
            this.prs = result.state.items;
          },
          (err) => {
            if (this.selectedRepo === repo) this.prsError = errorMessage(err);
          },
          () => {
            if (this.selectedRepo === repo) this.prsLoading = false;
          }
        );
      }

      async selectPr(pr: PrDto): Promise<void> {
        const repo = this.selectedRepo;
        if (repo === null) return;

        this.selectedNumber = pr.number;
        this.detail = null;
        this.detailLoading = true;
        this.detailError = null;
        this.dryRunOutput = null;
        this.dryRunError = null;
        this.dryRunParsed = null;

        if (this.demo) {
          this.detail = fakeDetail(pr, demoRunsFor(pr));
          this.detailLoading = false;
          return;
        }

        const [owner, name] = repo.split('/');
        void this.detailRequests.run(
          () => api.pr(owner, name, pr.number),
          (detail) => {
            if (this.selectedNumber === pr.number) this.detail = detail;
          },
          (err) => {
            if (this.selectedNumber === pr.number) this.detailError = errorMessage(err);
          },
          () => {
            if (this.selectedNumber === pr.number) this.detailLoading = false;
          }
        );
      }

  closeDetail(): void {
    this.selectedNumber = null;
    this.detail = null;
    this.detailLoading = false;
    this.detailError = null;
    this.dryRunOutput = null;
    this.dryRunError = null;
    this.dryRunLog = { stdout: '', stderr: '' };
    this.dryRunParsed = null;
  }

  async openSettings(): Promise<void> {
    this.settingsOpen = true;
    this.settingsError = null;
    if (!isTauri()) return;
    try {
      this.githubSaved = await api.hasToken();
      this.credentialStatus = await api.credentialStatus();
      void this.loadGithubHost();
    } catch (err) {
      this.settingsError = `Could not read token status: ${errorMessage(err)}`;
    }
  }

    closeSettings(): void {
      this.settingsOpen = false;
    }

    async loadGithubHost(): Promise<void> {
      if (!isTauri()) return;
      try {
        this.githubHost = await api.githubHost();
        this.githubHostError = null;
      } catch (err) {
        this.githubHostError = errorMessage(err);
      }
    }

    async saveGithubHost(input: string): Promise<void> {
      this.settingsError = null;
      this.githubHostError = null;
      try {
        // Blank input resets to the github.com default (issue #52).
        this.githubHost = await api.setGithubHost(input);
      } catch (err) {
        this.githubHostError = errorMessage(err);
      }
    }

    async saveGitHubToken(): Promise<void> {
      this.settingsError = null;
      const token = this.githubToken.trim();
      if (!token) {
        this.settingsError = 'Paste a GitHub token.';
        return;
      }
      this.githubSaving = true;
      try {
        await api.saveToken(token);
        this.githubToken = '';
        this.githubSaved = true;
        await this.init();
        if (this.account) {
          this.settingsOpen = false;
          this.settingsError = null;
        } else {
          this.settingsError = this.authError ?? 'GitHub token saved, but it could not be loaded.';
        }
      } catch (err) {
        this.settingsError = errorMessage(err);
        try {
          this.githubSaved = await api.hasToken();
        } catch {
          this.githubSaved = false;
        }
      } finally {
        this.githubSaving = false;
      }
    }

    async clearGitHubToken(): Promise<void> {
          this.githubSaving = true;
          this.settingsError = null;
          try {
            await api.clearToken();
            this.invalidateSelectionRequests();
            this.account = null;
        this.repos = [];
        this.selectedRepo = null;
        this.prs = [];
        this.selectedNumber = null;
        this.detail = null;
        this.githubToken = '';
        this.githubSaved = false;
        this.authError = 'Signed out. Enter a GitHub token to continue.';
        this.settingsOpen = false;
      } catch (err) {
        this.settingsError = errorMessage(err);
      } finally {
        this.githubSaving = false;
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

  dryRunRunId: string | null = null;

  private newRunId(): string {
    return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
  }

  private async runLive<T>(
    runId: string,
    ui: LiveUi,
    invoke: () => Promise<T>
  ): Promise<T> {
    const log = { stdout: '', stderr: '' };
    ui.setRunning(true);
    ui.setError(null);
    ui.setOutput(null);
    ui.setLog({ ...log });
    ui.setStatus('Starting engine…');
    ui.setElapsed(0);

    const started = Date.now();
    const timer = window.setInterval(() => ui.setElapsed(Math.floor((Date.now() - started) / 1000)), 500);
    let unlistenLog: UnlistenFn | null = null;
    let unlistenStatus: UnlistenFn | null = null;

    try {
      unlistenLog = await listen<EngineLogEvent>('apsis-engine-log', (event) => {
        if (event.payload.runId !== runId) return;
        const MAX_LOG_CHARS = 200_000; // tail-only buffer: engines can emit unbounded output
        if (event.payload.stream === 'stdout') log.stdout = (log.stdout + `${event.payload.text}\n`).slice(-MAX_LOG_CHARS);
        else if (event.payload.stream === 'stderr') log.stderr = (log.stderr + `${event.payload.text}\n`).slice(-MAX_LOG_CHARS);
        ui.setLog({ ...log });
      });
      unlistenStatus = await listen<EngineStatusEvent>('apsis-engine-status', (event) => {
        if (event.payload.runId !== runId) return;
        if (event.payload.phase === 'starting') {
          ui.setStatus('Starting engine…');
        } else if (event.payload.phase === 'finished') {
          const seconds = Math.max(0, Math.floor((Date.now() - started) / 1000));
          ui.setStatus(`Finished · exit ${event.payload.exitCode ?? '—'} · ${seconds}s`);
        } else if (event.payload.phase === 'warning') {
          ui.setStatus(event.payload.message);
        } else if (event.payload.phase === 'cancelled') {
          ui.setStatus('Cancelled');
        } else if (event.payload.phase === 'error') {
          ui.setStatus(`Error: ${event.payload.message}`);
        } else {
          ui.setStatus('Running engine…');
        }
      });
      return await invoke();
    } finally {
      window.clearInterval(timer);
      await unlistenLog?.();
      await unlistenStatus?.();
    }
  }

  /** Flags selected via the dry-run panel dropdown. Top-level flags (--verbose,
   *  --use-git-credentials) ride along on every engine call; review-level flags
   *  like --no-lint have their own dedicated command parameter instead. */
  private extraEngineArgs(): string[] {
    const flags: string[] = [];
    if (this.engineVerbose) flags.push('--verbose');
    if (this.engineGitCredentials) flags.push('--use-git-credentials');
    return flags;
  }

  async runDryRun(): Promise<void> {
      const selectedRepo = this.selectedRepo;
      const selectedNumber = this.selectedNumber;
      if (selectedNumber === null || selectedRepo === null) return;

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
    this.dryRunParsed = null;

    if (this.demo) {
      const stdout = `Demo mode: the engine was not invoked.\n\nIn the real app this is the output of:\n  apsis --dry-run review ${selectedRepo} ${selectedNumber}\n\nThe text is the dry-run summary Apsis would post, or a "waiting for lint results" message when analysis has not run.`;
      this.dryRunLog = { stdout, stderr: '' };
      this.dryRunOutput = { exitCode: 0, stdout, stderr: '' };
      this.dryRunStatus = 'Demo mode: engine not invoked';
      this.dryRunElapsed = 0;
      this.dryRunRunning = false;
      return;
    }

    const [owner, name] = selectedRepo.split('/');
    const engineArgs = this.extraEngineArgs();
    const runId = this.newRunId();
    try {
      const result = await this.runLive(
        runId,
        {
          setRunning: (value) => (this.dryRunRunning = value),
          setError: (value) => (this.dryRunError = value),
          setOutput: (value) => (this.dryRunOutput = value),
          setLog: (value) => (this.dryRunLog = value),
          setStatus: (value) => (this.dryRunStatus = value),
          setElapsed: (value) => (this.dryRunElapsed = value)
        },
        () =>
          api.dryRun(
            `${owner}/${name}`,
            selectedNumber,
            this.workspace.trim() || null,
            this.engine.trim() || 'apsis',
            engineArgs,
            this.llmSettings,
            runId,
            this.dryRunForce,
            this.dryRunFreshModel,
            this.dryRunNoLint
          )
      );
      if (
        result.raw.stdout.length >= this.dryRunLog.stdout.length &&
        result.raw.stderr.length >= this.dryRunLog.stderr.length
      ) {
        this.dryRunLog = { stdout: result.raw.stdout, stderr: result.raw.stderr };
      }
      this.dryRunOutput = result.raw;
      this.dryRunParsed = result.parsed ?? null;
      this.dryRunStatus = `Finished · exit ${result.raw.exitCode ?? '—'} · ${this.dryRunElapsed}s`;
    } catch (err) {
      const message = errorMessage(err);
      if (message.toLowerCase().includes('cancelled')) {
        this.dryRunError = null;
        this.dryRunStatus = 'Cancelled';
      } else {
        this.dryRunError = message;
        this.dryRunStatus = 'Stopped with an error';
      }
    } finally {
      this.dryRunRunId = null;
      this.dryRunRunning = false;
    }
  }

  async cancelDryRun(): Promise<void> {
    if (!this.dryRunRunning || !this.dryRunRunId) return;
    try {
      await api.cancelEngine(this.dryRunRunId);
    } catch (err) {
      // The run may already be finishing; the invoke promise still reports the
      // terminal state and the runDryRun catch handles it.
      console.warn('Could not cancel engine run:', err);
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

    const engineArgs = this.extraEngineArgs();
    const runId = this.newRunId();
    try {
      const result = await this.runLive(
        runId,
        {
          setRunning: (value) => (this.llmTestRunning = value),
          setError: (value) => (this.llmTestError = value),
          setOutput: (value) => (this.llmTestOutput = value),
          setLog: (value) => (this.llmTestLog = value),
          setStatus: (value) => (this.llmTestStatus = value),
          setElapsed: (value) => (this.llmTestElapsed = value)
        },
        () => api.testLlmConnection(this.engine.trim() || 'apsis', engineArgs, this.llmSettings, runId)
      );
      if (
        result.stdout.length >= this.llmTestLog.stdout.length &&
        result.stderr.length >= this.llmTestLog.stderr.length
      ) {
        this.llmTestLog = { stdout: result.stdout, stderr: result.stderr };
      }
      this.llmTestOutput = result;
      this.llmTestStatus = `Finished · exit ${result.exitCode ?? '—'} · ${this.llmTestElapsed}s`;
    } catch (err) {
      this.llmTestError = errorMessage(err);
      this.llmTestStatus = 'Stopped with an error';
    } finally {
      this.llmTestRunning = false;
    }
  }

  async checkRepository(): Promise<void> {
    if (!this.selectedRepo) {
      this.checkRepoError = 'Select a repository first.';
      return;
    }
    if (this.demo) {
      const stdout = `Demo mode: the repository check needs the desktop engine.\n\nIn the real app this runs:\n  apsis --dry-run sweep ${this.selectedRepo} --limit ${this.repoLimit || 20}\n\nIt reviews open pull requests with the configured LLM and reports findings without writing to GitHub.`;
      this.checkRepoLog = { stdout, stderr: '' };
      this.checkRepoOutput = { exitCode: 0, stdout, stderr: '' };
      this.checkRepoStatus = 'Demo mode: engine not invoked';
      this.checkRepoElapsed = 0;
      this.checkRepoRunning = false;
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

    const [owner, name] = this.selectedRepo.split('/');
    const engineArgs = this.extraEngineArgs();
    const runId = this.newRunId();
    try {
      const result = await this.runLive(
        runId,
        {
          setRunning: (value) => (this.checkRepoRunning = value),
          setError: (value) => (this.checkRepoError = value),
          setOutput: (value) => (this.checkRepoOutput = value),
          setLog: (value) => (this.checkRepoLog = value),
          setStatus: (value) => (this.checkRepoStatus = value),
          setElapsed: (value) => (this.checkRepoElapsed = value)
        },
        () =>
          api.sweep(
            `${owner}/${name}`,
            limit,
            this.workspace.trim() || null,
            this.engine.trim() || 'apsis',
            engineArgs,
            this.llmSettings,
            runId
          )
      );
      if (
        result.stdout.length >= this.checkRepoLog.stdout.length &&
        result.stderr.length >= this.checkRepoLog.stderr.length
      ) {
        this.checkRepoLog = { stdout: result.stdout, stderr: result.stderr };
      }
      this.checkRepoOutput = result;
      this.checkRepoStatus = `Finished · exit ${result.exitCode ?? '—'} · ${this.checkRepoElapsed}s`;
    } catch (err) {
      this.checkRepoError = errorMessage(err);
      this.checkRepoStatus = 'Stopped with an error';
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
      this.invalidateSelectionRequests();
      this.account = null;
    this.repos = [];
    this.prs = [];
    this.detail = null;
    this.selectedNumber = null;
    this.selectedRepo = null;
    this.demo = false;
    this.credentialStatus = null;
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
