<script lang="ts">
  import '../app.css';
  import { onMount } from 'svelte';
  import { getVersion } from '@tauri-apps/api/app';
  import { app } from '../lib/app.svelte';
  import { isTauri, timeAgo, type PrDto, type CheckState } from '../lib/api';
  import {
    filterPrs,
    sortPrs,
    sortRepos,
    prStateOf,
    type PrFilter,
    type PrSortKey,
    type RepoSortKey,
    type SortDir
  } from '../lib/listing';
  import { filterByView, sortByViewRecency } from '../lib/savedViews';
  
  let token = $state('');
  let githubHostInput = $state('');
  let githubAppClientId = $state('');
  
  // Pagination state
  let reposPage = $state(1);
  let perPage = $state(20);
  let prsPage = $state(1);
  let totalRepos = $state(0);
  let totalPages = $state(0);
  
  // Debounced repository search (issue #47): typing must not re-filter on
  // every keystroke; the query lands in app state after a short pause.
  let repoQueryTimer: ReturnType<typeof setTimeout> | null = null;
  function queueRepoQuery(value: string): void {
    if (repoQueryTimer !== null) clearTimeout(repoQueryTimer);
    repoQueryTimer = setTimeout(() => {
      app.repoQuery = value;
    }, 250);
  }
  
  // Load more repositories, then keep the local page window honest (issue #47).
  async function moreRepos(): Promise<void> {
    await app.loadMoreRepos();
    totalPages = Math.ceil(app.repos.length / perPage);
    if (reposPage > totalPages && totalPages > 0) {
      reposPage = totalPages;
    }
  }
  
  // Filter/sort state
  let repoFilter = $state<'all' | 'private' | 'public'>('all');
  let prFilter = $state<PrFilter>('open');
  // Repository and PR sorting are deliberately separate state: choosing a
  // repository sort must not change the pull-request order, or vice versa.
  let repoSortBy = $state<RepoSortKey>('updated');
  let repoSortDir = $state<SortDir>('desc');
  let prSortBy = $state<PrSortKey>('updated');
  let prSortDir = $state<SortDir>('desc');
  
  // Saved views persistence
  const VIEWS_KEY = 'apsis-saved-views';
  // '' = no view preset (the default): the select below offers an explicit
  // "All views" option so a filtering view is only ever applied when chosen,
  // never as a side effect of browser option auto-selection (#88).
  let savedViews = $state<'' | 'needs-attention' | 'failing-checks' | 'drafts' | 'recently-updated'>('');
  let viewTimestamp = $state<Date | null>(null);
  
  // Version badge: the real app version from the Tauri runtime; the
  // build-time fallback is baked in by Vite (vite.config.ts `define`).
  let appVersion = $state('');

  // Draggable, persisted workspace pane widths.
  const PANES_KEY = 'apsis-pane-widths';
  const REPOS_MIN = 200;
  const REPOS_MAX = 560;
  const DETAIL_MIN = 300;
  const DETAIL_MAX = 640;
  let paneRepos = $state(280);
  let paneDetail = $state(400);

  function clampWidth(value: number, min: number, max: number): number {
    return Math.min(max, Math.max(min, value));
  }

  function loadPaneWidths(): void {
    try {
      const raw = localStorage.getItem(PANES_KEY);
      if (!raw) return;
      const parsed = JSON.parse(raw) as { repos?: unknown; detail?: unknown };
      if (typeof parsed.repos === 'number' && Number.isFinite(parsed.repos)) {
        paneRepos = clampWidth(parsed.repos, REPOS_MIN, REPOS_MAX);
      }
      if (typeof parsed.detail === 'number' && Number.isFinite(parsed.detail)) {
        paneDetail = clampWidth(parsed.detail, DETAIL_MIN, DETAIL_MAX);
      }
    } catch {
      // Corrupt or unavailable storage: keep the defaults.
    }
  }

  function savePaneWidths(): void {
    try {
      localStorage.setItem(PANES_KEY, JSON.stringify({ repos: paneRepos, detail: paneDetail }));
    } catch {
      // Storage unavailable: widths stay session-only.
    }
  }

  // GitHub badge backgrounds are arbitrary hex from the API; derive a readable
  // foreground per label so contrast stays WCAG-clean for any palette (#69 axe).
  function labelTextColor(bg: string): string {
    const normalized = /^#?[0-9a-f]{6}$/i.exec((bg ?? '').trim());
    if (!normalized) return '#ffffff';
    let hex = normalized[0];
    if (hex[0] !== '#') hex = '#' + hex;
    const r = parseInt(hex.slice(1, 3), 16);
    const g = parseInt(hex.slice(3, 5), 16);
    const b = parseInt(hex.slice(5, 7), 16);
    // WCAG relative luminance via sRGB channel linearization and brightness cutoff.
    const lum = (channel: number) => {
      const c = channel / 255;
      return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
    };
    const brightness = 0.2126 * lum(r) + 0.7152 * lum(g) + 0.0722 * lum(b);
    return brightness > 0.45 ? '#0b0d10' : '#ffffff';
  }

  function startPaneDrag(which: 'repos' | 'detail', e: PointerEvent): void {
    e.preventDefault();
    const target = e.currentTarget as HTMLElement;
    target.setPointerCapture(e.pointerId);
    const startX = e.clientX;
    const startWidth = which === 'repos' ? paneRepos : paneDetail;
    const move = (ev: PointerEvent) => {
      const dx = ev.clientX - startX;
      if (which === 'repos') {
        paneRepos = clampWidth(startWidth + dx, REPOS_MIN, REPOS_MAX);
      } else {
        paneDetail = clampWidth(startWidth - dx, DETAIL_MIN, Math.min(DETAIL_MAX, window.innerWidth * 0.5));
      }
    };
    const end = (ev: PointerEvent) => {
      target.releasePointerCapture(ev.pointerId);
      target.removeEventListener('pointermove', move);
      target.removeEventListener('pointerup', end);
      target.removeEventListener('pointercancel', end);
      savePaneWidths();
    };
    target.addEventListener('pointermove', move);
    target.addEventListener('pointerup', end);
    target.addEventListener('pointercancel', end);
  }

  function paneDragKey(which: 'repos' | 'detail', e: KeyboardEvent): void {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    e.preventDefault();
    const step = e.shiftKey ? 48 : 16;
    const delta = e.key === 'ArrowLeft' ? -step : step;
    if (which === 'repos') {
      paneRepos = clampWidth(paneRepos + delta, REPOS_MIN, REPOS_MAX);
    } else {
      paneDetail = clampWidth(paneDetail - delta, DETAIL_MIN, DETAIL_MAX);
    }
    savePaneWidths();
  }

  function buildTimeVersion(): string {
    return typeof __APP_VERSION__ !== 'undefined' && __APP_VERSION__ ? `v${__APP_VERSION__}` : 'vdev';
  }

  function initVersion(): void {
    if (isTauri()) {
      getVersion()
        .then((version) => {
          appVersion = `v${version}`;
        })
        .catch(() => {
          appVersion = buildTimeVersion();
        });
    } else {
      appVersion = buildTimeVersion();
    }
  }

  onMount(() => {
    // Overview cards must reflect persisted review history on boot, not only
    // after a manual Overview nav click (issue #48 follow-up gap).
    void app.init().finally(() => app.refreshOverviewFromHistory());
    loadPaneWidths();
    initVersion();
    // Restore saved view from localStorage — best-effort: storage can throw in
    // privacy modes or restricted webviews and must never break startup (#72).
    let stored: string | null = null;
    try { stored = localStorage.getItem(VIEWS_KEY); } catch { /* storage unavailable */ }
    const validViews: readonly string[] = ['needs-attention', 'failing-checks', 'drafts', 'recently-updated'];
    if (stored && validViews.includes(stored)) {
      savedViews = stored as typeof savedViews;
      viewTimestamp = new Date();
    }
  });
  
  function open(url: string): void {
    window.open(url, '_blank', 'noopener');
  }
  
  function mergeText(value: boolean | null): string {
    if (value === true) return 'mergeable';
    if (value === false) return 'conflicts';
    return 'merge unknown';
  }
  
  function dot(state: CheckState): string {
    return state;
  }
  
  function formatLog(log: { stdout: string; stderr: string }): string {
    return `--- stdout ---\n${log.stdout}${log.stderr ? `\n--- stderr ---\n${log.stderr}` : ''}`;
  }
  
  // Save view to localStorage
  function saveView(): void {
    try { localStorage.setItem(VIEWS_KEY, savedViews); } catch { /* storage unavailable — view stays in-memory */ }
    viewTimestamp = new Date();
  }
  
  // Compute filtered/sorted repos
  function filteredRepos() {
    const all = app.repos || [];
    let filtered = all;
    
    // Apply the debounced search query (issue #47). Server-side search is a
    // follow-up; this at least searches everything loaded, not one local page.
    const q = (app.repoQuery ?? '').trim().toLowerCase();
    if (q) {
      filtered = filtered.filter(
        (r) =>
          r.nameWithOwner.toLowerCase().includes(q) ||
          (r.description ?? '').toLowerCase().includes(q)
      );
    }
    
    // Apply filter
    if (repoFilter !== 'all') {
      filtered = filtered.filter(r => r.private === (repoFilter === 'private'));
    }
    
    // Apply sort
    // Repositories carry only name/stars/updatedAt — every offered key is one
    // of those real fields (issue #46: no silent fallbacks for checks/files).
    filtered = sortRepos(filtered, repoSortBy, repoSortDir);
    
    // Apply pagination
    const start = (reposPage - 1) * perPage;
    const end = start + perPage;
    return filtered.slice(start, end);
  }
  
  // Compute filtered PRs for selected repo
  function filteredPrs() {
    if (!app.selectedRepo) return [];
    let filtered = app.prs || [];
    
    // Apply PR filter
    // Filters key off the PR lifecycle state, never `mergeable`: a mergeable
    // open PR is open, not merged (issue #46).
    filtered = filterPrs(filtered, prFilter);

    // Saved views narrow the list further on top of the lifecycle filter;
    // selection stays functional in-session even when storage is blocked (#72).
    // All four views are implemented via the pure preset module (#88): the
    // pre-fix inline branches only covered drafts and failing-checks, so
    // needs-attention and recently-updated silently did nothing.
    filtered = filterByView(filtered, savedViews);
    
    // Apply sort
    // The recently-updated view is a deterministic recency-first preset that
    // intentionally ignores the user's column/sort selection (issue #88).
    filtered = savedViews === 'recently-updated'
      ? sortByViewRecency(filtered)
      : sortPrs(filtered, prSortBy, prSortDir);
    
    // Apply pagination
    const start = (prsPage - 1) * perPage;
    const end = start + perPage;
    return filtered.slice(start, end);
  }
  
  async function loadRepos(): Promise<void> {
    if (app.busy) return;
    $: app.busy = true;
    try {
      await app.selectRepo(app.selectedRepo ?? 'mwbreur/apsis');
      // Compute total pages after data loads
      totalPages = Math.ceil((reposPage > 0 ? app.repos.length : 0) / perPage);
      if (reposPage > totalPages && totalPages > 0) {
        reposPage = totalPages;
      }
    } catch (e) {
      app.error = `Failed to load repositories: ${e}`;
    } finally {
      $: app.busy = false;
    }
  }

  async function loadPrs(): Promise<void> {
    if (app.busy || !app.selectedRepo) return;
    $: app.busy = true;
    try {
      app.prsLoading = true;
    } catch (e) {
      app.prsError = `Failed to load pull requests: ${e}`;
    } finally {
      $: app.busy = false;
    }
  }
  
  async function loadMoreRepos(): Promise<void> {
    if (app.busy || reposPage >= totalPages) return;
    reposPage++;
    await loadRepos();
  }
  
  function prevPage(): void {
    if (reposPage > 1) reposPage--;
  }
  
  function nextPage(): void {
    if (reposPage < totalPages) reposPage++;
  }
  
  function setRepoFilter(f: typeof repoFilter): void {
    repoFilter = f;
    reposPage = 1;
    // Demo mode holds the full repo list locally; re-selecting would only
    // spin the busy flag. Filtering is purely client-side there.
    if (!app.demo) void loadRepos();
  }
  
  function setPrFilter(f: typeof prFilter): void {
    prFilter = f;
    prsPage = 1;
    // The component-level loadPrs() is a no-op stub outside Tauri (data is
    // already local in demo mode) — calling it pins prsLoading and leaves
    // skeleton rows where the filtered list should render.
    if (!app.demo) void loadPrs();
  }
  
  function setRepoSortBy(s: RepoSortKey): void {
    // Cycle direction if same sort
    if (repoSortBy === s) repoSortDir = repoSortDir === 'asc' ? 'desc' : 'asc';
    else { repoSortBy = s; repoSortDir = 'desc'; }
  }

  function setPrSortBy(s: PrSortKey): void {
    if (prSortBy === s) prSortDir = prSortDir === 'asc' ? 'desc' : 'asc';
    else { prSortBy = s; prSortDir = 'desc'; }
  }
  
  function setView(v: typeof savedViews): void {
    savedViews = v;
    saveView();
  }
</script>

<div class="shell">
  <header class="topbar">
    <div class="brand">
      <img class="logo" src="/logo.png" alt="Apsis" />
      <div>
        <h1 class="brand-title">Apsis Console <span class="version-badge" data-testid="app-version" title="Apsis Console version">{appVersion}</span></h1>
      </div>
    </div>
    <nav class="topnav" aria-label="Primary">
      {#each app.navItems as item (item.id)}
        <button
          class="topnav-item"
          class:active={app.navSelected === item.id}
          aria-current={app.navSelected === item.id ? 'page' : undefined}
          onclick={() => {
            app.navSelected = item.id as typeof app.navSelected;
            if (item.id === 'overview') app.loadOverview();
            if (item.id === 'overview' || item.id === 'review' || item.id === 'policies') {
              window.scrollTo({ top: 0 });
            }
          }}
        >
          <span class="topnav-icon" aria-hidden="true">{item.icon}</span>
          <span class="topnav-label">{item.label}</span>
        </button>
      {/each}
    </nav>
    
    <div class="account">
      {#if app.account}
        {#if app.account.avatarUrl}
          <img class="avatar" src={app.account.avatarUrl} alt="" />
        {:else}
          <span class="avatar">{app.account.login.slice(0, 1).toUpperCase()}</span>
        {/if}
        <span class="login">{app.account.login}</span>
        {#if app.demo}<span class="badge demo">demo</span>{/if}
        <button class="ghost small" onclick={() => void app.openSettings()}>Settings</button>
        <button class="ghost" onclick={() => void app.logout()}>Sign out</button>
      {:else}
        <span class="muted">Not signed in</span>
      {/if}
    </div>
  </header>

  {#if app.account && app.repos.length > 0}
    <div class="repo-context-bar" role="region" aria-label="Active repository">
      <span class="muted small">Active repository</span>
      <select
        class="search small repo-picker"
        aria-label="Choose repository"
        onchange={($event) => { const v = ($event.target as HTMLSelectElement).value; if (v) void app.selectRepo(v); }}
      >
        <option value="">Choose repository…</option>
        {#each app.repos as repo (repo.nameWithOwner)}
          <option value={repo.nameWithOwner} selected={app.selectedRepo === repo.nameWithOwner}>{repo.nameWithOwner}</option>
        {/each}
      </select>
    </div>
  {/if}



  {#if app.navSelected === 'overview' && app.account}
    <section class="overview-dashboard" aria-label="Overview dashboard">
      <div class="overview-grid">
        <div class="overview-card review-volume">
          <h2>Review Volume</h2>
          <!-- Issue #48: totals reconcile with the persisted review history. -->
          <div class="stats">{app.overview.reviewVolume.total} recorded events</div>
          <div class="stats">{app.overview.reviewVolume.passing} approved</div>
          <div class="stats">{app.overview.reviewVolume.failing} changes requested</div>
          <div class="stats">{app.overview.reviewVolume.pending} other activity</div>
          <div class="stats muted small">
            pass rate {app.overview.passRate === null ? 'unknown (no decisions yet)' : `${Math.round(app.overview.passRate * 100)}%`} ·
            block rate {app.overview.blockRate === null ? 'unknown' : `${Math.round(app.overview.blockRate * 100)}%`} ·
            7-day trend {app.overview.trend}
          </div>
          {#if app.overview.activityByDay.length > 0}
            <div class="stats muted small activity-by-day">
              {#each app.overview.activityByDay as day (day.date)}
                <span>{day.date.slice(5)}: {day.total}</span>
              {/each}
            </div>
          {/if}
        </div>
        {#if app.overview.repositoriesNeedingAttention > 0}
          <div class="overview-card repos-needing-attention">
            <!-- Issue #48: derived from real review events (requested changes), not star counts. -->
            <h2>Repositories With Requested Changes</h2>
            <span>{app.overview.repositoriesNeedingAttention}</span>
          </div>
        {/if}
        {#if app.overview.recentReviewActivity.length > 0}
          <div class="overview-card recent-activity">
            <h2>Recent Review Activity</h2>
            <div class="activity-list">
              {#each app.overview.recentReviewActivity as pr (pr.number)}
                <div class="activity-item">
                  <span class="pr-number">#{pr.number}</span>
                  <span class="pr-title">{pr.title.substring(0, 40)}${pr.title.length > 40 ? '…' : ''}</span>
                </div>
              {/each}
            </div>
          </div>
        {/if}
        {#if app.overview.emptyState}
          <div class="overview-card empty-state">
            <span>No review activity</span>
          </div>
        {/if}
      </div>
    </section>
  {/if}

  {#if app.navSelected === 'review' && app.account}
    <section class="review-history" aria-label="Review history">
      <div class="panel-head row">
        <h2>Review History</h2>
        <div class="filter-row">
          <select aria-label="Filter review history" bind:value={app.reviewFilter}>
            <option value="all">All</option>
            <option value="mine">Mine</option>
            <option value="by-repo">By Repository</option>
            <option value="by-action">By Action</option>
          </select>
          <input bind:value={app.reviewSearch} placeholder="Search reviews…" />
          <button class="ghost" onclick={() => void app.exportReviewHistory()}>Export Evidence</button>
        </div>
      </div>
      <div class="history-table">
        {#each app.getFilteredHistory() as entry (entry.id)}
          <div class="history-row">
            <span class="history-time">{new Date(entry.timestamp).toLocaleString()}</span>
            <span class="history-action">{entry.action}</span>
            <span class="history-repo">{entry.repo}</span>
            <span class="history-pr">#{entry.prNumber}</span>
            <span class="history-user">{entry.user}</span>
            <span class="history-details">{entry.details}</span>
          </div>
        {:else}
          <div class="empty">No review history yet.</div>
        {/each}
      </div>
    </section>
  {/if}

  {#if app.navSelected === 'policies' && app.account}
    <section class="policy-profiles">
      <div class="panel-head row">
        <h2>Policy Profiles</h2>
        <button class="primary small" onclick={() => void app.createPolicyProfile()}>Create Profile</button>
      </div>
      <p class="muted small">Local drafts only — profiles are not persisted or engine-synced; resolve a trusted policy below for authoritative state.</p>
      <div class="profile-grid">
        {#each app.policyProfiles as profile (profile.id)}
          <div class="profile-card {app.activeProfile === profile.id ? 'active' : ''}">
            <div class="profile-head">
              <h3>{profile.name}</h3>
              <span class="badge">{profile.enabled ? 'enabled' : 'disabled'}</span>
            </div>
            <p class="profile-desc">{profile.description}</p>
            <div class="conditions">
              {#each profile.conditions as cond (cond.field + cond.operator + cond.value)}
                <div class="condition">{cond.field} {cond.operator} {cond.value}</div>
              {/each}
            </div>
            <button class="ghost" onclick={() => void app.checkPolicyDrift(profile.id)}>Check Drift</button>
          </div>
        {:else}
          <div class="empty">No policy profiles defined.</div>
        {/each}
      </div>
      <div class="trusted-policy">
        <h3>Trusted policy resolver</h3>
        <p class="muted small">
          Resolve profiles from pinned trusted sources through the engine
          (<code>apsis policy-resolve --json</code>) — issue #49 — instead of local heuristics alone.
        </p>
        <label class="field">
          <span>Source specs (comma-separated)</span>
          <input
            bind:value={app.trustedPolicySources}
            type="text"
            autocomplete="off"
            spellcheck="false"
            placeholder="organization=owner/repo:policies/org.yaml@main, repository=owner/repo:policies/repo.yaml"
          />
        </label>
        <button class="ghost small" disabled={app.trustedPolicyLoading} onclick={() => void app.importTrustedPolicy()}>
          {app.trustedPolicyLoading ? 'Resolving…' : 'Resolve trusted policy'}
        </button>
        {#if app.trustedPolicyError}
          <p class="muted small">{app.trustedPolicyError}</p>
        {/if}
        {#if app.trustedPolicy}
          <div class="drift-report">
            <h3>Resolved trusted policy</h3>
            <p class="muted small">
              version {app.trustedPolicy.version ?? 'unknown'} • constraints applied:
              {app.trustedPolicy.constraints_applied ? 'yes' : 'no'}
            </p>
            <pre>{JSON.stringify(app.trustedPolicy.effective ?? {}, null, 2)}</pre>
          </div>
        {/if}
      </div>
      {#if app.driftDetected}
        <div class="drift-report">
          <h3>Drift Report — {app.driftDetected.repo}</h3>
          <p>{app.driftDetected.summary}</p>
          <p class="muted small">Synthetic check — placeholder values, not engine-verified governance results.</p>
          <ul>
            {#each app.driftDetected.violations as violation (violation.rule)}
              <li>{violation.rule}: {violation.current} vs expected {violation.expected} (<span class="severity">{violation.severity}</span>)</li>
            {/each}
          </ul>
        </div>
      {/if}
    </section>
  {/if}

    {#if app.error}
    <div class="banner error">
      <span>{app.error}</span>
      <button onclick={() => void app.init()}>Retry</button>
    </div>
  {/if}
  
  {#if !app.account}
    <main class="center">
      <section class="card login">
        <h1>Connect GitHub</h1>
        {#if app.authError}
          <div class="banner warning">
            <span>{app.authError}</span>
            {#if app.githubSaved}
              <button onclick={() => void app.openSettings()}>Update token</button>
            {/if}
          </div>
        {/if}
        <p class="muted">
          Apsis Console reads repository and pull-request metadata, plus CI check results.
          It does not post comments, labels, statuses, or commits. The token is stored in
          your OS keychain and never sent to the webview.
        </p>
        
        <label class="field">
          <span>Fine-grained personal access token</span>
          <input
            bind:value={token}
            type="password"
            autocomplete="off"
            spellcheck="false"
            placeholder="github_pat_…"
            onkeydown={(event) => {
              if (event.key === 'Enter' && token) void app.connect(token);
            }}
          />
        </label>
        
        <button class="primary" disabled={!token || app.busy} onclick={() => void app.connect(token)}>
          {app.busy ? 'Connecting…' : 'Connect and load repositories'}
        </button>
        
        <div class="settings-actions">
          <button class="ghost small" onclick={() => void app.openSettings()}>Settings</button>
        </div>
        
        <div class="field">
          <span>Or connect with your GitHub App</span>
          <input
            bind:value={githubAppClientId}
            autocomplete="off"
            spellcheck="false"
            placeholder="GitHub App client ID"
          />
        </div>
        <button
          class="ghost"
          disabled={!githubAppClientId.trim() || app.busy}
          onclick={() => void app.connectGithubApp(githubAppClientId)}
        >
          {app.busy && app.githubAppLogin ? 'Waiting for GitHub authorization…' : 'Continue with GitHub App'}
        </button>
        {#if app.githubAppLogin}
          <div class="banner">
            <span>
              Enter code <strong>{app.githubAppLogin.userCode}</strong> at
              <a href={app.githubAppLogin.verificationUri} target="_blank" rel="noreferrer">{app.githubAppLogin.verificationUri}</a>.
              This window will finish sign-in automatically. Code expires in {Math.ceil(app.githubAppLogin.expiresIn / 60)} minutes.
            </span>
          </div>
        {/if}
        <ul class="fine">
          <li><strong>Repository access</strong>: select the repositories you want to read.</li>
          <li><strong>Permissions</strong>: Metadata (read), Contents (read), Pull requests (read), Issues (read), Checks (read), Commit statuses (read), Actions metadata (read).</li>
          <li><strong>Not needed</strong>: write access, admin, or any scope that lets Apsis post to GitHub.</li>
        </ul>
        <p class="muted small">
          A classic token with <code>repo</code> read-only works too, but grants more than this app needs.
        </p>
      </section>
    </main>
  {:else}
    <main
      class="workspace"
      class:with-detail={app.selectedNumber !== null}
      style="--w-repos: {paneRepos}px; --w-detail: {paneDetail}px"
    >
      <aside class="repos" aria-label="Repositories">
        <div class="panel-head">
          <h2>Repositories</h2>
          <span class="count">{app.repos.length}</span>
        </div>
        <div class="repos-controls">
          <input
            class="search small"
            placeholder="Search repositories…"
            value={app.repoQuery}
            oninput={(e) => queueRepoQuery((e.target as HTMLInputElement).value)}
          />
          <select class="search small" aria-label="Filter by visibility" onchange={($event) => setRepoFilter(($event.target as HTMLSelectElement).value as 'all' | 'private' | 'public')}>
            <option value="all">All repositories</option>
            <option value="private">Private only</option>
            <option value="public">Public only</option>
          </select>
          <select class="search small" aria-label="Sort repositories" onchange={($event) => setRepoSortBy(($event.target as HTMLSelectElement).value as RepoSortKey)}>
            <option value="updated">Sort by recently updated</option>
            <option value="oldest">Sort by least recently updated</option>
            <option value="stars">Sort by stars</option>
            <option value="name">Sort by name</option>
          </select>
          <span class="small sort-dir" title="Sort direction">{repoSortDir === 'asc' ? '↑' : '↓'}</span>
        </div>
        <div class="repo-scroll">
          {#if !app.busy && filteredRepos().length === 0}
            <p class="muted small">No repositories match that filter.</p>
          {/if}
          
          {#if app.busy}
            <p class="muted small">Loading repositories…</p>
          {:else}
            <div class="repo-list">
              {#each filteredRepos() as repo (repo.nameWithOwner)}
                <button
                  class="repo"
                  class:active={app.selectedRepo === repo.nameWithOwner}
                  onclick={() => void app.selectRepo(repo.nameWithOwner)}
                >
                  <span class="repo-name">{repo.nameWithOwner}</span>
                  <span class="repo-sub">
                    {repo.private ? 'private' : 'public'} · ★ {repo.stars} · {timeAgo(repo.updatedAt)}
                  </span>
                  {#if repo.description}<span class="repo-desc">{repo.description}</span>{/if}
                </button>
              {/each}
            </div>
          {/if}
        </div>
        <div class="repos-footer">
          <div class="repos-footer-row">
            <span class="small muted" data-testid="repos-loaded">{app.repos.length} loaded{app.repoPages.hasNextPage ? ' — more available' : ''}</span>
            {#if app.repoPages.hasNextPage}
              <button class="ghost small" disabled={app.reposLoadingMore} onclick={() => void moreRepos()}>
                {app.reposLoadingMore ? 'Loading…' : 'Load more repositories'}
              </button>
            {/if}
          </div>
          {#if totalPages > 1}
            <div class="pagination">
              <button class="ghost small" onclick={prevPage} disabled={reposPage <= 1}>← Prev</button>
              <span>{reposPage} of {totalPages}</span>
              <button class="ghost small" onclick={nextPage} disabled={reposPage >= totalPages}>Next →</button>
            </div>
          {/if}
        </div>
      </aside>
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div
        class="splitter repos-splitter"
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize repositories pane"
        aria-valuenow={paneRepos}
        aria-valuemin={120}
        aria-valuemax={480}
        tabindex="0"
        onpointerdown={(e) => startPaneDrag('repos', e)}
        onkeydown={(e) => paneDragKey('repos', e)}
      ></div>
      
      <section class="prs">
        <div class="panel-head row">
          <div>
            <h2>Pull requests</h2>
            <span class="muted small">{app.selectedRepo ?? 'No repository selected'}</span>
          </div>
          <div class="head-actions">
            <button
              class="ghost small"
              disabled={app.prsLoading}
              onclick={() => app.selectedRepo && void app.selectRepo(app.selectedRepo)}
            >
              Refresh
            </button>
          </div>
        </div>
        <div class="prs-controls">
          <select class="search small" aria-label="Filter pull requests by state" onchange={($event) => setPrFilter(($event.target as HTMLSelectElement).value as PrFilter)}>
            <option value="open">Open pull requests</option>
            <option value="closed">Closed pull requests</option>
            <option value="merged">Merged pull requests</option>
            <option value="draft">Draft pull requests</option>
          </select>
          <select class="search small" aria-label="Sort pull requests" onchange={($event) => setPrSortBy(($event.target as HTMLSelectElement).value as PrSortKey)}>
            <option value="updated">Sort by recently updated</option>
            <option value="oldest">Sort by oldest</option>
            <option value="newest">Sort by newest</option>
            <option value="checks">Sort by check state</option>
            <option value="files">Sort by changed files</option>
          </select>
          <select class="search small" aria-label="Saved view" data-testid="view-select" value={savedViews} onchange={($event) => setView(($event.target as HTMLSelectElement).value as typeof savedViews)}>
            <option value="">All views</option>
            <option value="needs-attention">Needs attention</option>
            <option value="failing-checks">Failing checks</option>
            <option value="drafts">Drafts</option>
            <option value="recently-updated">Recently updated</option>
          </select>
          {#if prSortBy === 'updated' || prSortBy === 'checks' || prSortBy === 'files'}
            <span class="small">{prSortDir === 'asc' ? '↑' : '↓'}</span>
          {/if}
          {#if app.prPages.hasNextPage}
            <span class="small muted" data-testid="prs-loaded">{app.prs.length} loaded — more available</span>
            <button class="ghost small" disabled={app.prsLoadingMore} onclick={() => void app.loadMorePrs()}>
              {app.prsLoadingMore ? 'Loading…' : 'Load more pull requests'}
            </button>
          {/if}
        </div>
        
        {#if app.prsError}
          <div class="banner error">
            <span>{app.prsError}</span>
            <button onclick={() => app.selectedRepo && void app.selectRepo(app.selectedRepo)}>Retry</button>
          </div>
        {:else if app.prsLoading}
          <div class="pr-list">
            {#each Array(6) as _}
              <div class="pr skeleton">
                <span class="dot skeleton-dot"></span>
                <span class="pr-body">
                  <span class="line w70"></span>
                  <span class="line w40"></span>
                </span>
              </div>
            {/each}
          </div>
        {:else if app.prs.length === 0}
          <div class="empty">No pull requests in this repository.</div>
        {:else}
          <div class="pr-list">
            {#each filteredPrs() as pr (pr.number)}
              <button
                class="pr"
                class:active={app.selectedNumber === pr.number}
                onclick={() => void app.selectPr(pr)}
              >
                <span class="dot {dot(pr.checks)}"></span>
                <span class="pr-body">
                  <span class="pr-title">
                    #{pr.number} {pr.title}
                    {#if pr.draft}<span class="badge draft">draft</span>{/if}
                    {#if prStateOf(pr) !== 'OPEN'}<span class="badge">{prStateOf(pr).toLowerCase()}</span>{/if}
                  </span>
                  <span class="pr-meta">
                    {pr.author} · +{pr.additions} −{pr.deletions} · {pr.changedFiles} files · {timeAgo(pr.updatedAt)}
                  </span>
                </span>
                <span class="pr-side">
                  <span class="check-text {pr.checks}">{pr.checks}</span>
                  <span class="merge" class:bad={pr.mergeable === false}>{mergeText(pr.mergeable)}</span>
                  {#if pr.labels.length > 0}
                    <span class="labels">
                      {#each pr.labels.slice(0, 2) as label}
                        <span class="label" style:background={'#' + label.color} style:color={labelTextColor(label.color)}>{label.name}</span>
                      {/each}
                    </span>
                  {/if}
                </span>
              </button>
            {/each}
          </div>
          
          {#if app.prs.length > (prsPage - 1) * perPage + perPage}
            <div class="pagination">
              <button class="ghost small" onclick={() => prsPage > 1 ? prsPage-- : null}>← Prev</button>
              <span>{prsPage} of {Math.ceil((app.prs.length || 0) / perPage)}</span>
              <button class="ghost small" onclick={() => prsPage++}>Next →</button>
            </div>
          {/if}
        {/if}
      </section>
      
      {#if app.selectedNumber !== null}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
       <div
         class="splitter detail-splitter"
         role="separator"
         aria-orientation="vertical"
         aria-label="Resize detail pane"
        aria-valuenow={paneDetail}
        aria-valuemin={120}
        aria-valuemax={720}
         tabindex="0"
         onpointerdown={(e) => startPaneDrag('detail', e)}
         onkeydown={(e) => paneDragKey('detail', e)}
       ></div>
        <aside class="detail" aria-label="Pull request details">
          {#if app.detailLoading}
            <div class="panel-head"><h2>Pull request</h2></div>
            <div class="skeleton detail-skeleton">
              <div class="line w80"></div>
              <div class="line w50"></div>
              <div class="line w90"></div>
            </div>
          {:else if app.detailError}
            <div class="banner error">
              <span>{app.detailError}</span>
              <button
                onclick={() => {
                  const pr = app.prs.find((item: PrDto) => item.number === app.selectedNumber);
                  if (pr) void app.selectPr(pr);
                }}
                >Retry
              </button>
            </div>
          {:else if app.detail}
            <div class="detail-head">
              <div>
                <div class="muted small mono">{app.selectedRepo}</div>
                <h2>#{app.detail.number} {app.detail.title}</h2>
              </div>
              <button class="ghost small" onclick={() => void app.openDetail(app.detail!.url)}>Open on GitHub</button>
              <button class="ghost small detail-close" aria-label="Close details" onclick={() => app.selectedNumber = null}>✕</button>
            </div>
            
            <div class="detail-meta">
              <span>{app.detail.author}</span>
              <span>{app.detail.baseRef ?? '(deleted)'} ← {app.detail.headRef ?? '(deleted)'}</span>
              <span>+{app.detail.additions} −{app.detail.deletions}</span>
              <span>{app.detail.changedFiles} files</span>
              {#if app.detail.draft}<span class="badge draft">draft</span>{/if}
              {#if app.detail.mergeable === false}
                <span class="badge warn">conflicts</span>
              {:else if app.detail.mergeable === true}
                <span class="badge ok">mergeable</span>
              {:else}
                <span class="badge">merge unknown</span>
              {/if}
            </div>
            
            <section class="block">
              <div class="block-head">
                <h3>Checks</h3>
                <span class="muted small">
                  {app.detail.checks.total} · source: {app.detail.checks.source}
                </span>
              </div>
              <div class="check-summary">
                <span class="dot big {dot(app.detail.checks.state)}"></span>
                <div>
                  <strong>{app.detail.checks.state}</strong>
                  <div class="muted small">
                    {app.detail.checks.succeeded} passing · {app.detail.checks.failed} failing · {app.detail.checks.pending} pending
                  </div>
                </div>
              </div>
              <div class="runs">
                {#each app.detail.checkRuns as run (run.name + '|' + run.kind)}
                  <div class="run">
                    <span class="dot {dot(run.state)}"></span>
                    <span class="run-name">{run.name}</span>
                    <span class="run-kind">{run.kind}</span>
                    {#if run.url}
                      <a href={run.url} target="_blank" rel="noreferrer" class="muted small">details</a>
                    {/if}
                  </div>
                {:else}
                  <p class="muted small">No check runs reported for this commit.</p>
                {/each}
              </div>
            </section>
            
            <section class="block">
              <div class="block-head">
                <h3>Dry run</h3>
                <span class="muted small">writes nothing</span>
              </div>
              <div class="dryrun-grid">
                <label class="field wide">
                  <span>Workspace clone (optional)</span>
                  <input bind:value={app.workspace} placeholder="C:\path\to\base\repo" spellcheck="false" />
                </label>
                <label class="field">
                  <span>Engine</span>
                  <input bind:value={app.engine} placeholder="apsis" spellcheck="false" />
                </label>
                <div class="field">
                  <span>Engine flags</span>
                  <details class="flags-dropdown">
                    <summary>{[app.engineVerbose && '--verbose', app.engineGitCredentials && '--use-git-credentials', app.dryRunNoLint && '--no-lint'].filter(Boolean).join(' ') || 'None'}</summary>
                    <div class="flags-panel">
                      <label title="Print engine actions as they are executed — useful when no output is visible at all."><input type="checkbox" bind:checked={app.engineVerbose} /> --verbose</label>
                      <label title="Pass your GitHub identity as the Actor when running commands a user would otherwise have to run alone (needs a gh token read from the keychain; per-repo config overrides via repo pins)."><input type="checkbox" bind:checked={app.engineGitCredentials} /> --use-git-credentials</label>
                      <label title="Skip the local linters entirely — engine still posts findings for review but does not run ruff/cargo clippy before posting."><input type="checkbox" bind:checked={app.dryRunNoLint} /> --no-lint</label>
                    </div>
                  </details>
                </div>
              </div>
              <button class="primary small" disabled={app.dryRunRunning} onclick={() => void app.runDryRun()}>
                {app.dryRunRunning ? 'Running engine…' : 'Run dry run'}
              </button>
              <button class="small" disabled={!app.dryRunRunning} onclick={() => void app.cancelDryRun()}>Cancel</button>
              <div class="dryrun-flags">
                <label title="Re-run the review even if nothing changed since the last run">
                  <input type="checkbox" bind:checked={app.dryRunForce} /> Force re-review
                </label>
                <label title="Dispose of the LLM cache and force a fresh model run">
                  <input type="checkbox" bind:checked={app.dryRunFreshModel} /> Fresh model cache
                </label>
              </div>
              
              <div class="settings-actions">
                <button class="small" onclick={() => void app.locateEngine()} disabled={app.engineLocating}>
                  {app.engineLocating ? 'Locating…' : 'Locate engine'}
                </button>
                {#if app.engineError}<div class="banner error"><span>{app.engineError}</span></div>{/if}
              </div>
              
              {#if app.dryRunError}
                <div class="banner error"><span>{app.dryRunError}</span></div>
              {/if}
              {#if app.dryRunOutput && (app.dryRunOutput.stdoutTruncated || app.dryRunOutput.stderrTruncated)}
                <div class="banner warning">
                  <span>Engine output was truncated; the final text shows the head and tail.</span>
                </div>
              {/if}
              <p class="muted small">
                If <code>apsis</code> is not on PATH, click <strong>Locate engine</strong>. If that
                fails, install it with <code>pip install .</code> or
                <code>uv tool install .</code>, or paste the full path to
                <code>apsis.exe</code> in the engine field.
              </p>
              
              {#if app.dryRunRunning || app.dryRunLog.stdout || app.dryRunLog.stderr || app.dryRunOutput}
                <div class="dryrun-live">
                  <div class="dryrun-status">
                    <span class="status-dot {app.dryRunRunning ? 'running' : 'done'}"></span>
                    <span>{app.dryRunStatus || (app.dryRunRunning ? 'Running engine…' : 'Finished')}</span>
                    <span class="muted small">{app.dryRunElapsed}s</span>
                  </div>
                  {#if app.dryRunParsed}
                    {@const p = app.dryRunParsed}
                    {@const verdict = (p.verdict ?? 'NEEDS CHANGES').toUpperCase()}
                    <div class="dryrun-bar {verdict === 'READY' ? 'ok' : verdict === 'WAITING' || verdict === 'SKIPPED' ? 'warn' : 'fail'}">
                      <span class="dryrun-verdict">{verdict}</span>
                      <span class="muted small">blocking {p.blocking} · advisory {p.advisory}</span>
                    </div>
                    {#if p.waitingOn && p.waitingOn.length > 0}
                      <div class="dryrun-waiting">
                        <span class="muted small">Waiting on</span>
                        {#each p.waitingOn as item}<span class="chip">{item}</span>{/each}
                      </div>
                    {/if}
                    {#if p.findings && p.findings.length > 0}
                      <div class="dryrun-findings">
                        {#each p.findings as finding}
                          <div class="dryrun-finding {finding.severity === 'blocking' ? 'severity-blocking' : 'severity-advisory'}">
                            <div class="dryrun-find-head">
                              <strong>{finding.title || finding.check || finding.ruleId}</strong>
                              {#if finding.path}<code>{finding.path}{finding.startLine != null ? `:${finding.startLine}` : ''}</code>{/if}
                              <span class="severity-pill {finding.severity === 'blocking' ? 'pill-blocking' : 'pill-advisory'}">{finding.severity}</span>
                            </div>
                            {#if finding.detail}<p class="dryrun-find-detail">{finding.detail}</p>{/if}
                            {#if finding.references && finding.references.length > 0}
                              <div class="dryrun-find-refs">
                                {#each finding.references as ref}
                                  {#if ref.startsWith('http')}<a href={ref} target="_blank" rel="noreferrer">{ref}</a>{:else}<span>{ref}</span>{/if}
                                {/each}
                              </div>
                            {/if}
                          </div>
                        {/each}
                      </div>
                    {:else}
                      <p class="muted small">No findings were reported.</p>
                    {/if}
                    {#if p.body}
                      <details class="dryrun-comment">
                        <summary>What the engine would post</summary>
                        <pre class="dryrun-output">{p.body}</pre>
                      </details>
                    {/if}
                    {#if app.dryRunLog.stdout || app.dryRunLog.stderr}
                      <details class="dryrun-raw">
                        <summary>Raw engine output</summary>
                        <pre class="dryrun-output">{formatLog(app.dryRunLog)}</pre>
                      </details>
                    {/if}
                  {:else}
                    {#if app.dryRunLog.stdout || app.dryRunLog.stderr}
                      <pre class="dryrun-output">{formatLog(app.dryRunLog)}</pre>
                    {:else if app.dryRunOutput}
                      <pre class="dryrun-output">{app.dryRunOutput.stdout}{app.dryRunOutput.stderr ? `\n--- stderr ---\n${app.dryRunOutput.stderr}` : ''}</pre>
                    {:else}
                      <p class="muted small">Waiting for engine output…</p>
                    {/if}
                  {/if}
                </div>
              {:else}
                <p class="muted small">
                  Runs <code>apsis --dry-run review OWNER/REPO NUMBER</code> with the token in the child
                  environment. The LLM settings above are passed as <code>APSIS_LLM_*</code>
                  variables; the API key comes from the OS keyring. Set the engine/args above if
                  it is not on PATH (for example <code>uv</code> with args <code>run apsis</code>
                  from the apsis checkout).
                </p>
              {/if}
            </section>
            
            {#if app.detail.body}
              <section class="block">
                <h3>Description</h3>
                <pre class="body">{app.detail.body}</pre>
              </section>
            {/if}
            {#if app.detail.labels.length > 0}
              <section class="block">
                <h3>Labels</h3>
                <div class="labels">
                  {#each app.detail.labels as label}
                    <span class="label" style:background={'#' + label.color} style:color={labelTextColor(label.color)}>{label.name}</span>
                  {/each}
                </div>
              </section>
            {/if}
          {/if}
        </aside>
      {/if}
    </main>
  {/if}
  
  {#if app.settingsOpen}
    <div class="modal-backdrop" role="presentation">
      <div class="modal" role="dialog" aria-modal="true" aria-label="Settings">
        <div class="modal-head">
          <div>
            <p class="modal-eyebrow">Global</p>
            <h2>Settings</h2>
          </div>
          <button class="icon-button" onclick={() => app.closeSettings()} aria-label="Close settings">×</button>
        </div>
        
        <p class="muted small">
          GitHub tokens and AI settings apply to every dry run, repository check and connection
          test. Tokens stay in the OS keyring; non-secret values are stored locally in this app.
        </p>
        
        <section class="block github-settings">
          <div class="block-head">
            <h3>GitHub access</h3>
            <span class="muted small">
              {#if app.credentialStatus}
                {app.credentialStatus.kind === 'pat' ? 'Personal access token' : app.credentialStatus.kind === 'github_app' ? `GitHub App (${app.credentialStatus.clientId})` : 'Not connected'}
                {app.credentialStatus.valid ? '' : ' — reauthorize required'}
              {:else if app.githubSaved}
                Saved in Windows Credential Manager
              {:else}
                No token saved
              {/if}
            </span>
          </div>
          
          {#if app.credentialStatus && app.credentialStatus.kind !== 'none'}
            <div class="credential-info">
              <p class="muted small">
                <strong>Host:</strong>
                {app.githubHost?.kind === 'enterprise' ? `${app.githubHost.scheme}://${app.githubHost.hostname}` : 'github.com (default)'}
              </p>
              <p class="muted small">
                <strong>Method:</strong> {app.credentialStatus.kind === 'pat' ? 'Personal access token' : 'GitHub App device flow'}
              </p>
              {#if app.credentialStatus.kind === 'github_app'}
                <p class="muted small">
                  <strong>Client ID:</strong> {app.credentialStatus.clientId}
                </p>
              {/if}
              {#if app.credentialStatus.expiresAt}
                <p class="muted small">
                  <strong>Token expires:</strong> {new Date(app.credentialStatus.expiresAt * 1000).toLocaleString()}
                </p>
              {/if}
              <p class="muted small">
                <strong>Scopes:</strong> {app.credentialStatus.scopes.length > 0 ? app.credentialStatus.scopes.join(', ') : '(App permissions, not OAuth scopes)'}
              </p>
              <p class="muted small">
                <strong>Repositories:</strong> {app.credentialStatus.repositories.length > 0 ? app.credentialStatus.repositories.slice(0, 5).join(', ') + (app.credentialStatus.repositories.length > 5 ? ` …and ${app.credentialStatus.repositories.length - 5} more` : '') : 'None'}
              </p>
              {#if !app.credentialStatus.valid}
                <div class="banner warning">
                  <span>{app.credentialStatus.error || 'Credential rejected by GitHub. Reauthorize to continue.'}</span>
                </div>
              {/if}
            </div>
            <label class="field">
              <span>GitHub Enterprise host</span>
              <input
                bind:value={githubHostInput}
                type="text"
                autocomplete="off"
                spellcheck="false"
                placeholder="https://git.example.com — blank resets to github.com"
              />
            </label>
            <button class="ghost small" onclick={() => void app.saveGithubHost(githubHostInput)}>Save host</button>
            {#if app.githubHostError}
              <p class="muted small">{app.githubHostError}</p>
            {/if}
          {/if}
          
          <label class="field wide">
            <span>Fine-grained personal access token</span>
            <input
              bind:value={app.githubToken}
              type="password"
              autocomplete="new-password"
              spellcheck="false"
              placeholder={app.githubSaved ? 'Saved — leave blank to keep' : 'Paste a token'}
            />
          </label>
          <div class="settings-actions">
            <button class="small" disabled={app.githubSaving} onclick={() => void app.saveGitHubToken()}>
              {app.githubSaving ? 'Saving…' : 'Save token'}
            </button>
            {#if app.githubSaved}
              <button class="small" onclick={() => void app.clearGitHubToken()}>Remove saved token</button>
            {/if}
          </div>
          <p class="muted small">
            Leave the token blank to keep the saved token. Saving a new one replaces the old one.
            The token never reaches the webview.
          </p>
        </section>
        
        <div class="modal-grid">
          <label class="field wide">
            <span>Server URL</span>
            <input bind:value={app.llmSettings.baseUrl} placeholder="http://localhost:8000/v1" spellcheck="false" />
          </label>
          <label class="field">
            <span>Provider</span>
            <select bind:value={app.llmSettings.provider}>
              <option value="">Repo config / auto</option>
              <option value="auto">Auto</option>
              <option value="hermes">Hermes</option>
              <option value="openai-compatible">OpenAI-compatible</option>
              <option value="anthropic">Anthropic</option>
              <option value="none">Disabled</option>
            </select>
          </label>
          <label class="field">
            <span>Temperature</span>
            <input type="number" step="0.05" bind:value={app.llmSettings.temperature} placeholder="0.6" />
          </label>
          <label class="field wide">
            <span>Review model</span>
            <input bind:value={app.llmSettings.reviewModel} placeholder="e.g. NousResearch/Hermes-4-70B" spellcheck="false" />
          </label>
          <label class="field wide">
            <span>Small model</span>
            <input bind:value={app.llmSettings.smallModel} placeholder="optional" spellcheck="false" />
          </label>
          <label class="field wide">
            <span>API key</span>
            <input
              type="password"
              bind:value={app.llmApiKey}
              placeholder={app.llmApiKeySaved ? 'Saved in OS keyring — leave blank to use it' : 'Optional — stored in OS keyring'}
              spellcheck="false"
              autocomplete="new-password"
            />
          </label>
        </div>
        
        <div class="settings-actions">
          <button class="small" onclick={() => void app.saveLlmSettings()}>Save settings</button>
          <button class="small" onclick={() => void app.saveLlmApiKey()}>Save API key</button>
          <button class="small" onclick={() => void app.testLlmConnection()} disabled={app.llmTestRunning}>
            {app.llmTestRunning ? 'Testing…' : 'Test connection'}
          </button>
          {#if app.llmApiKeySaved}
            <button class="small" onclick={() => void app.clearLlmApiKey()}>Remove saved key</button>
          {/if}
          {#if app.llmSettingsSaved}<span class="muted small">Settings saved</span>{/if}
          {#if app.llmApiKeySaved && !app.llmApiKey}<span class="muted small">API key saved</span>{/if}
        </div>
        
        {#if app.settingsError}
          <div class="banner error"><span>{app.settingsError}</span></div>
        {/if}
        {#if app.llmTestError}
          <div class="banner error"><span>{app.llmTestError}</span></div>
        {/if}
        {#if app.llmTestRunning || app.llmTestLog.stdout || app.llmTestLog.stderr || app.llmTestOutput}
          <div class="dryrun-live">
            <div class="dryrun-status">
              <span class="status-dot {app.llmTestRunning ? 'running' : 'done'}"></span>
              <span>{app.llmTestStatus || (app.llmTestRunning ? 'Testing connection…' : 'Finished')}</span>
              <span class="muted small">{app.llmTestElapsed}s</span>
            </div>
            {#if app.llmTestLog.stdout || app.llmTestLog.stderr}
              <pre class="dryrun-output llm-test-output">{formatLog(app.llmTestLog)}</pre>
            {:else if app.llmTestOutput}
              <pre class="dryrun-output llm-test-output">{app.llmTestOutput.stdout}{app.llmTestOutput.stderr ? `\n--- stderr ---\n${app.llmTestOutput.stderr}` : ''}</pre>
            {:else}
              <p class="muted small">Waiting for engine output…</p>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  {/if}
  
  {#if app.demo}
    <footer class="demo-bar">
      Demo mode: the app is running outside Tauri, so this data is synthetic and no token was used.
    </footer>
  {/if}
</div>

<style>
  .shell {
    /* Definite height so panes cap to the viewport and scroll internally.
       min-height alone let tall content (e.g. a long repo list) stretch the
       whole window past 100vh, dragging the top bar off-screen. */
    height: 100vh;
    height: 100dvh;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }
  
  .topbar {
    height: 58px;
    flex: 0 0 58px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 18px;
    border-bottom: 1px solid var(--border);
    background: rgba(11, 15, 26, 0.92);
    backdrop-filter: blur(12px);
  }
  
  .brand {
    display: flex;
    align-items: center;
    gap: 11px;
  }
  
  .brand img.logo {
    height: 34px;
    width: auto;
    display: block;
  }
  
  .brand div {
    display: flex;
    flex-direction: column;
    line-height: 1.15;
  }
  
  .brand span {
    font-size: 11px;
    color: var(--muted);
  }
  
  .brand .brand-title {
    font-size: 12px;
    font-weight: 600;
    color: var(--fg);
    display: inline-flex;
    align-items: center;
    margin: 0;
  }
  
  .brand .version-badge {
    display: inline-block;
    margin-left: 6px;
    padding: 1px 6px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--panel);
    color: var(--accent);
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.02em;
  }
  
  .topnav {
    display: flex;
    align-items: center;
    gap: 2px;
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: none;
  }
  
  .topnav::-webkit-scrollbar {
    display: none;
  }
  
  .topnav-item {
    all: unset;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 7px 10px;
    border-radius: 9px;
    color: var(--muted);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    white-space: nowrap;
  }
  
  .topnav-item:hover {
    background: var(--panel);
    color: var(--fg);
  }
  
  .topnav-item.active {
    background: var(--accent-soft);
    color: var(--accent);
  }
  
  .topnav-item:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: 1px;
  }
  
  .topnav-icon {
    font-size: 13px;
    line-height: 1;
  }
  
  .account {
    display: flex;
    align-items: center;
    gap: 9px;
    font-size: 13px;
  }
  
  .avatar {
    width: 26px;
    height: 26px;
    border-radius: 50%;
    display: inline-grid;
    place-items: center;
    overflow: hidden;
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 12px;
    font-weight: 700;
    object-fit: cover;
  }
  
  .login {
    max-width: none;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  
  .center {
    flex: 1;
    display: grid;
    place-items: center;
    padding: 32px 20px;
    /* Setup/login view must stay reachable on short windows now that the
       shell no longer grows with content. */
    overflow-y: auto;
  }
  
  .workspace {
    flex: 1;
    display: grid;
    grid-template-columns: var(--w-repos, 280px) 6px minmax(0, 1fr);
    min-height: 0;
  }
  
  .splitter {
    cursor: col-resize;
    background: transparent;
    border: none;
    padding: 0;
    position: relative;
    touch-action: none;
  }
  
  .splitter::after {
    content: '';
    position: absolute;
    top: 0;
    bottom: 0;
    left: 2px;
    right: 2px;
    background: transparent;
    transition: background 120ms ease;
  }
  
  .splitter:hover::after,
  .splitter:focus-visible::after {
    background: color-mix(in srgb, var(--accent) 45%, transparent);
  }
  
  .splitter:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: -2px;
  }
  
  .workspace.with-detail {
    grid-template-columns: var(--w-repos, 280px) 6px minmax(0, 1fr) 6px var(--w-detail, 400px);
  }
  
  .repos,
  .prs,
  .detail {
    min-height: 0;
    background: var(--bg);
  }
  
  .repos {
    border-right: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    padding: 14px 12px 10px;
    gap: 10px;
    min-width: 0;
    overflow: hidden;
  }
  
  .repos-controls {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
  }
  
  .sort-dir {
    min-width: 14px;
    text-align: center;
  }
  
  .repo-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding-right: 2px;
  }
  
  .repos-footer {
    flex: 0 0 auto;
    display: flex;
    flex-direction: column;
    gap: 6px;
    border-top: 1px solid var(--border);
    padding-top: 8px;
  }
  
  .repos-footer-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  
  .prs {
    display: flex;
    flex-direction: column;
    min-width: 0;
    border-right: 1px solid var(--border);
  }
  
  .detail {
    border-left: 1px solid var(--border);
    padding: 16px;
    overflow-y: auto;
  }
  
  .panel-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  
  .panel-head h2 {
    font-size: 13px;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--muted);
    font-weight: 600;
  }
  
  .panel-head.row {
    align-items: flex-start;
    padding: 16px 16px 10px;
    display: grid;
  }
  
  .panel-head.row div {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  
  .head-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  
  .count {
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 999px;
    padding: 1px 8px;
    font-size: 11px;
    color: var(--muted);
  }
  
  .search {
    width: 100%;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 8px 10px;
    color: var(--fg);
    font-size: 13px;
    outline: none;
  }
  
  .search:focus {
    border-color: var(--accent);
  }
  
  .prs-controls {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
    margin: 0 16px 8px;
  }
  
  .pagination {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    margin-top: 8px;
    color: var(--muted);
    font-size: 11px;
  }
  
  .repo-list {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  
  .repo {
    all: unset;
    border: 1px solid transparent;
    border-radius: 9px;
    padding: 9px 10px;
    display: flex;
    flex-direction: column;
    gap: 3px;
    cursor: pointer;
    text-align: left;
  }
  
  .repo:hover {
    background: var(--panel);
  }
  
  .repo.active {
    background: var(--accent-soft);
    border-color: color-mix(in srgb, var(--accent) 40%, transparent);
  }
  
  .repo-name {
    font-size: 13px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  
  .repo-sub,
  .pr-meta {
    font-size: 11px;
    color: var(--muted);
  }
  
  .repo-desc {
    font-size: 11px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  
  .pr-list {
    flex: 1;
    overflow-y: auto;
    padding: 0 10px 20px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  
  .pr {
    all: unset;
    display: grid;
    grid-template-columns: 9px minmax(0, 1fr) auto;
    gap: 10px;
    align-items: start;
    padding: 11px 10px;
    border-radius: 9px;
    cursor: pointer;
    border: 1px solid transparent;
  }
  
  .pr:hover {
    background: var(--panel);
  }
  
  .pr.active {
    background: var(--accent-soft);
    border-color: color-mix(in srgb, var(--accent) 35%, transparent);
  }
  
  .pr.skeleton {
    background: transparent;
    cursor: default;
  }
  
  .pr-body {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
  }
  
  .pr-title {
    font-size: 13px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  
  .pr-side {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 6px;
    padding-top: 2px;
  }
  
  .check-text {
    font-size: 11px;
    text-transform: capitalize;
    min-width: 58px;
    text-align: right;
  }
  
  .check-text.success { color: var(--ok); }
  .check-text.failure { color: var(--bad); }
  .check-text.pending { color: var(--warn); }
  .check-text.neutral, .check-text.skipped { color: var(--muted); }
  
  .merge {
    font-size: 11px;
    color: var(--muted);
  }
  
  .merge.bad {
    color: var(--bad);
  }
  
  .labels {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    justify-content: flex-end;
  }
  
  .label {
    font-size: 10px;
    font-weight: 600;
    padding: 1px 6px;
    border-radius: 999px;
    max-width: 110px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  
  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    display: inline-block;
    background: var(--muted);
    flex: 0 0 auto;
    margin-top: 4px;
  }
  
  .dot.success { background: var(--ok); }
  .dot.failure { background: var(--bad); }
  .dot.pending { background: var(--warn); }
  .dot.neutral, .dot.skipped { background: var(--muted); }
  .dot.expected, .dot.unknown { background: var(--muted); opacity: 0.65; }
  
  .dot.big {
    width: 12px;
    height: 12px;
    margin-top: 3px;
  }
  
  .detail-head {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    align-items: flex-start;
    margin-bottom: 8px;
  }
  
  .detail-head h2 {
    font-size: 16px;
    line-height: 1.25;
    margin: 4px 0 0;
  }
  
  .detail-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 12px;
    font-size: 11px;
    color: var(--muted);
    padding-bottom: 14px;
    border-bottom: 1px solid var(--border);
  }
  
  .block {
    padding: 14px 0;
    border-bottom: 1px solid var(--border);
  }
  
  .block:last-child {
    border-bottom: 0;
  }
  
  .block-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
  }
  
  h3 {
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.07em;
    color: var(--muted);
    font-weight: 600;
    margin: 0 0 10px;
  }
  
  .check-summary {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 10px 12px;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 9px;
    margin-bottom: 8px;
  }
  
  .check-summary strong {
    text-transform: capitalize;
  }
  
  .runs {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  
  .run {
    display: grid;
    grid-template-columns: 9px minmax(0, 1fr) auto auto;
    gap: 8px;
    align-items: center;
    padding: 7px 8px;
    border-radius: 7px;
    font-size: 12px;
  }
  
  .run:hover {
    background: var(--panel);
  }
  
  .run-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  
  .run-kind {
    font-size: 10px;
    color: var(--muted);
    text-transform: capitalize;
  }
  
  .body {
    margin: 0;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 9px;
    padding: 12px;
    font-size: 12px;
    line-height: 1.45;
    white-space: pre-wrap;
    word-break: break-word;
    max-height: 360px;
    overflow: auto;
  }
  
  .banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: 12px 16px;
    padding: 10px 12px;
    border-radius: 9px;
    font-size: 12px;
    border: 1px solid;
  }
  
  .banner.error {
    background: var(--bad-soft);
    border-color: color-mix(in srgb, var(--bad) 40%, transparent);
    color: var(--bad);
  }
  
  .banner.warning {
    background: color-mix(in srgb, var(--warn) 12%, transparent);
    border-color: color-mix(in srgb, var(--warn) 40%, transparent);
    color: var(--warn);
  }
  
  .github-settings {
    margin-top: 10px;
    border-top: 1px solid var(--border);
  }
  
  .github-settings .field {
    margin: 8px 0 0;
  }
  
  .empty {
    margin: 40px auto;
    color: var(--muted);
    font-size: 13px;
    text-align: center;
  }
  
  .center .card {
    width: min(520px, 100%);
  }
  
  .login {
    padding: 28px;
  }
  
  .login h1 {
    font-size: 22px;
    margin: 0 0 8px;
  }
  
  .login > p {
    font-size: 13px;
    color: var(--muted);
    margin: 0 0 18px;
    line-height: 1.5;
  }
  
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-bottom: 12px;
  }
  
  .field span {
    font-size: 12px;
    color: var(--muted);
  }
  
  .field input {
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 9px;
    padding: 11px 12px;
    color: var(--fg);
    font-size: 13px;
    font-family: ui-monospace, SFMono-Regular, monospace;
    outline: none;
  }
  
  .field input:focus {
    border-color: var(--accent);
  }

  .flags-dropdown { position: relative; }
  .flags-dropdown summary { list-style: none; cursor: pointer; background: var(--panel); border: 1px solid var(--border); border-radius: 9px; padding: 11px 12px; color: var(--fg); font-size: 13px; font-family: ui-monospace, SFMono-Regular, monospace; outline: none; }
  .flags-dropdown summary::-webkit-details-marker { display: none; }
  .flags-dropdown[open] summary { border-color: var(--accent); border-bottom-left-radius: 0; border-bottom-right-radius: 0; }
  .flags-panel { position: absolute; z-index: 20; min-width: 280px; background: var(--panel); border: 1px solid var(--accent); border-top: 0; border-radius: 0 0 9px 9px; padding: 10px 12px; display: flex; flex-direction: column; gap: 8px; }
  .flags-panel label { display: flex; gap: 8px; align-items: baseline; font-size: 12px; color: var(--fg); cursor: pointer; white-space: nowrap; }
  .flags-panel input[type="checkbox"] { accent-color: var(--accent); flex-shrink: 0; }
  
  .primary {
    width: 100%;
    background: var(--accent);
    color: #06111d;
    border: 0;
    border-radius: 9px;
    padding: 11px 14px;
    font-size: 13px;
    font-weight: 700;
    cursor: pointer;
  }
  
  .primary:disabled {
    opacity: 0.5;
    cursor: default;
  }
  
  .fine {
    margin: 18px 0 0;
    padding-left: 18px;
    color: var(--muted);
    font-size: 11px;
    line-height: 1.55;
  }
  
  .fine li {
    margin: 4px 0;
  }
  
  .small {
    font-size: 11px;
  }
  
  .muted {
    color: var(--muted);
  }
  
  code {
    font-family: ui-monospace, SFMono-Regular, monospace;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 1px 4px;
  }
  
  .ghost {
    background: transparent;
    border: 1px solid var(--border);
    color: var(--fg);
    border-radius: 8px;
    padding: 6px 10px;
    font-size: 12px;
    cursor: pointer;
  }
  
  .ghost:hover {
    border-color: var(--accent);
  }
  
  .ghost:focus-visible,
  .repo:focus-visible,
  .pr:focus-visible,
  .search:focus-visible,
  .field input:focus-visible,
  .field select:focus-visible,
  .icon-button:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: 1px;
  }
  
  .ghost.small {
    padding: 4px 8px;
    font-size: 11px;
  }
  
  .ghost:disabled {
    opacity: 0.5;
    cursor: default;
  }
  
  .badge {
    font-size: 10px;
    background: var(--panel);
    border: 1px solid var(--border);
    color: var(--muted);
    border-radius: 999px;
    padding: 1px 7px;
    margin-left: 6px;
    text-transform: capitalize;
  }
  
  .badge.draft {
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  
  .badge.ok {
    color: var(--ok);
    border-color: color-mix(in srgb, var(--ok) 40%, transparent);
  }
  
  .badge.warn {
    color: var(--warn);
    border-color: color-mix(in srgb, var(--warn) 40%, transparent);
  }
  
  .badge.demo {
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--warn);
  }
  
  .skeleton {
    background: linear-gradient(90deg, var(--panel) 25%, var(--skel) 50%, var(--panel) 75%);
    background-size: 200% 100%;
    animation: shimmer 1.2s infinite;
  }
  
  @keyframes shimmer {
    from { background-position: 200% 0; }
    to { background-position: -200% 0; }
  }
  
  .line {
    height: 10px;
    border-radius: 4px;
    background: var(--panel);
  }
  
  .line.w40 { width: 40%; }
  .line.w50 { width: 50%; }
  .line.w70 { width: 70%; }
  .line.w80 { width: 80%; }
  .line.w90 { width: 80%; }
  
  .pr.skeleton {
    border: 0;
  }
  
  .skeleton-dot {
    background: var(--panel);
    animation: none;
  }
  
  .detail-skeleton {
    padding: 16px 4px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  
  .dryrun-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
    margin-bottom: 10px;
  }
  
  .dryrun-grid .field {
    margin: 0;
  }
  
  .dryrun-grid .field.wide {
    grid-column: 1 / -1;
  }
  
  .dryrun-grid .field input {
    padding: 8px 10px;
    font-size: 12px;
  }
  
  .settings-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
    margin: 0 0 8px;
  }
  
  .settings-actions .small {
    padding: 6px 10px;
    font-size: 11px;
  }
  
  .primary.small {
    width: auto;
    padding: 8px 12px;
    font-size: 12px;
  }
  
  .dryrun-meta {
    margin: 10px 0 6px;
    font-size: 11px;
    color: var(--muted);
  }
  
  .dryrun-output {
    margin: 0;
    max-height: 320px;
    overflow: auto;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 9px;
    padding: 12px;
    font-size: 11px;
    line-height: 1.45;
    white-space: pre-wrap;
    word-break: break-word;
  }
  
  .dryrun-live {
    margin-top: 10px;
  }
  
  .dryrun-status {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 6px;
    font-size: 12px;
  }
  
  .status-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--muted);
    flex: 0 0 auto;
  }
  
  .status-dot.running {
    background: var(--accent);
    animation: status-pulse 1s ease-in-out infinite;
  }
  
  .status-dot.done {
    background: var(--ok);
  }

  .dryrun-flags {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    margin: 0 0 10px;
    font-size: 11px;
    color: var(--muted);
  }

  .dryrun-flags label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    cursor: pointer;
    user-select: none;
  }

  .dryrun-flags input {
    accent-color: var(--accent);
  }

  .dryrun-bar {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 2px 0 8px;
    padding: 8px 11px;
    border-radius: 9px;
    font-size: 12px;
    border: 1px solid;
  }

  .dryrun-bar.ok {
    background: color-mix(in srgb, var(--ok) 10%, transparent);
    border-color: color-mix(in srgb, var(--ok) 35%, transparent);
  }

  .dryrun-bar.fail {
    background: color-mix(in srgb, var(--bad) 10%, transparent);
    border-color: color-mix(in srgb, var(--bad) 35%, transparent);
  }

  .dryrun-bar.warn {
    background: color-mix(in srgb, var(--warn) 12%, transparent);
    border-color: color-mix(in srgb, var(--warn) 40%, transparent);
  }

  .dryrun-verdict {
    font-weight: 700;
    letter-spacing: 0.5px;
  }

  .dryrun-bar.ok .dryrun-verdict { color: var(--ok); }
  .dryrun-bar.fail .dryrun-verdict { color: var(--bad); }
  .dryrun-bar.warn .dryrun-verdict { color: var(--warn); }

  .dryrun-waiting {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    font-size: 11px;
    margin: 0 0 8px;
  }

  .chip {
    background: color-mix(in srgb, var(--warn) 14%, transparent);
    border: 1px solid color-mix(in srgb, var(--warn) 35%, transparent);
    color: var(--warn);
    padding: 2px 8px;
    border-radius: 999px;
    font-size: 11px;
  }

  .dryrun-findings {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 2px 0 0;
  }

  .dryrun-finding {
    background: var(--panel);
    border: 1px solid var(--border);
    border-left: 3px solid var(--muted);
    border-radius: 9px;
    padding: 9px 11px;
    font-size: 12px;
  }

  .dryrun-finding.severity-blocking { border-left-color: var(--bad); }
  .dryrun-finding.severity-advisory { border-left-color: color-mix(in srgb, var(--warn) 70%, transparent); }

  .dryrun-find-head {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .dryrun-find-head strong {
    font-size: 12px;
  }

  .dryrun-find-head code {
    font-size: 10px;
    color: var(--muted);
    word-break: break-all;
  }

  .severity-pill {
    margin-left: auto;
    padding: 1px 7px;
    border-radius: 999px;
    font-size: 10px;
    text-transform: uppercase;
    letter-spacing: 0.4px;
    border: 1px solid;
  }

  .pill-blocking {
    color: var(--bad);
    background: color-mix(in srgb, var(--bad) 10%, transparent);
    border-color: color-mix(in srgb, var(--bad) 35%, transparent);
  }

  .pill-advisory {
    color: var(--warn);
    background: color-mix(in srgb, var(--warn) 12%, transparent);
    border-color: color-mix(in srgb, var(--warn) 35%, transparent);
  }

  .dryrun-find-detail {
    margin: 5px 0 0;
    font-size: 11px;
    color: var(--muted);
    line-height: 1.5;
  }

  .dryrun-find-refs {
    margin: 6px 0 0;
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    font-size: 11px;
  }

  .dryrun-find-refs a {
    color: var(--accent);
  }

  .dryrun-find-refs span {
    color: var(--muted);
  }

  .dryrun-comment {
    margin: 8px 0 0;
  }

  .dryrun-comment summary,
  .dryrun-raw summary {
    cursor: pointer;
    font-size: 11px;
    color: var(--muted);
    padding: 4px 0;
    user-select: none;
  }

  .dryrun-comment pre,
  .dryrun-raw pre {
    margin-top: 6px;
  }
  
  @keyframes status-pulse {
    0%, 100% { opacity: 1; }
    50% { opacity: 0.35; }
  }
  
  .dryrun-running {
    height: 64px;
  }
  
  .demo-bar {
    border-top: 1px solid var(--border);
    padding: 8px 16px;
    font-size: 11px;
    color: var(--warn);
    background: var(--bg);
  }
  
  .topbar {
    height: 52px;
    flex-basis: 52px;
    padding: 0 14px;
    background:
      linear-gradient(180deg, rgba(255, 255, 255, 0.035), transparent),
      rgba(10, 15, 27, 0.96);
  }
  
  .brand img.logo {
    height: 30px;
  }
  
  .brand div span {
    font-size: 10px;
    letter-spacing: 0.04em;
  }
  
  
  .repos,
  .prs,
  .detail {
    padding-top: 0;
  }
  
  .repos {
    padding: 12px 10px;
  }
  
  .prs {
    padding-top: 0;
  }
  
  .detail {
    padding: 12px;
  }
  
  .panel-head.row {
    padding: 12px 12px 8px;
  }
  
  .pr-list {
    padding: 0 8px 14px;
  }
  
  .pr {
    padding: 9px 9px;
    gap: 8px;
  }
  
  .pr-title {
    font-size: 12.5px;
  }
  
  .repo {
    padding: 8px 9px;
  }
  
  .repo-name {
    font-size: 12.5px;
  }
  
  .block-head h3,
  h3 {
    margin-bottom: 8px;
    font-size: 11px;
  }
  
  .detail-head h2 {
    font-size: 15px;
  }
  
  .detail-meta {
    padding-bottom: 10px;
    font-size: 10.5px;
  }
  
  .check-summary {
    padding: 8px 10px;
  }
  
  .run {
    padding: 6px 7px;
    font-size: 11.5px;
  }
  
  .body {
    padding: 10px;
    font-size: 11.5px;
  }
  
  .modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: grid;
    place-items: center;
    padding: 20px;
    background: rgba(3, 7, 15, 0.72);
    backdrop-filter: blur(4px);
  }
  
  .modal {
    width: min(760px, 100%);
    max-height: 88vh;
    overflow-y: auto;
    padding: 18px;
    border: 1px solid var(--border);
    border-radius: 16px;
    background: var(--panel);
    box-shadow: 0 24px 80px rgba(0, 0, 0, 0.45);
  }
  
  .modal-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 16px;
    margin-bottom: 8px;
  }
  
  .modal-eyebrow {
    margin: 0 0 2px;
    color: var(--accent);
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.1em;
    text-transform: uppercase;
  }
  
  .modal-head h2 {
    margin: 0;
    font-size: 20px;
  }
  
  .icon-button {
    width: 32px;
    height: 32px;
    border: 1px solid var(--border);
    border-radius: 9px;
    background: transparent;
    color: var(--fg);
    font-size: 20px;
    line-height: 1;
    cursor: pointer;
  }
  
  .icon-button:hover {
    border-color: var(--accent);
  }
  
  .modal-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
    margin: 14px 0 4px;
  }
  
  .modal-grid .field {
    margin: 0;
  }
  
  .modal-grid .field.wide {
    grid-column: 1 / -1;
  }
  
  .modal-grid .field input,
  .modal-grid .field select {
    padding: 9px 10px;
    font-size: 12px;
  }
  
  .modal .settings-actions {
    margin-top: 12px;
  }
  
  /* Narrow-width affordances (#67): the repo picker and detail close button
     only exist where the panes they supplement are hidden. */
  .repo-picker,
  .detail-close {
    display: none;
  }
  @media (max-width: 1100px) {
    .workspace.with-detail {
      grid-template-columns: var(--w-repos, 240px) 6px minmax(0, 1fr);
    }
    .workspace:not(.with-detail) .detail,
    .workspace:not(.with-detail) .detail-splitter {
      display: none;
    }
    /* Detail becomes a bottom-sheet drawer instead of disappearing (#67). */
    .workspace.with-detail .detail {
      position: fixed;
      left: 0;
      right: 0;
      bottom: 0;
      max-height: 58vh;
      border-right: none;
      border-top: 1px solid var(--border);
      background: var(--panel);
      z-index: 40;
      overflow-y: auto;
      box-shadow: 0 -8px 24px rgb(0 0 0 / 0.35);
    }
    .detail-close {
      display: inline-flex;
    }
  }
  
  /* Overview dashboard cards (#73 #74) — the markup shipped without styles; these
     rules give the grid, stat chips and activity list their intended layout. */
  .overview-dashboard {
    margin-top: 14px;
  }

  .overview-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(250px, 1fr));
    gap: 12px;
    align-items: start;
  }

  .overview-card {
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 12px 14px;
    min-width: 0;
  }

  .overview-card h2 {
    margin: 0 0 8px;
    font-size: 11px;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  .stats {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 13px;
    color: var(--fg);
    padding: 1px 0;
  }

  .stats.small {
    font-size: 12px;
  }

  .activity-by-day {
    flex-direction: row;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 4px;
  }

  .activity-by-day span {
    background: var(--accent-soft);
    color: var(--muted);
    border-radius: 6px;
    padding: 2px 7px;
    font-size: 11px;
    white-space: nowrap;
  }

  .repos-needing-attention span {
    display: inline-block;
    margin-top: 2px;
    font-size: 26px;
    font-weight: 700;
    color: var(--accent);
  }

  .activity-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 260px;
    overflow-y: auto;
    margin-top: 4px;
  }

  .activity-item {
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 7px;
    font-size: 12px;
    min-width: 0;
  }

  .activity-item .pr-number {
    font-weight: 600;
    color: var(--accent);
    white-space: nowrap;
  }

  .activity-item .pr-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--fg);
  }

  .empty-state {
    display: grid;
    place-items: center;
    min-height: 96px;
    color: var(--muted);
    font-size: 12px;
  }
  @media (max-width: 960px) {
    .workspace {
      grid-template-columns: var(--w-repos, 240px) 6px minmax(0, 1fr);
    }
    .workspace.with-detail {
      grid-template-columns: var(--w-repos, 240px) 6px minmax(0, 1fr);
    }
    .detail,
    .detail-splitter {
      display: none;
    }
    .repos .repo-desc {
      display: none;
    }
    .topnav-label {
      display: none;
    }
    .topnav-item {
      padding: 7px 8px;
    }
  }
  
  @media (max-width: 800px) {
    .workspace,
    .workspace.with-detail {
      grid-template-columns: minmax(0, 1fr);
    }
    .repos,
    .repos-splitter {
      display: none;
    }
    .prs {
      border-right: none;
    }
    /* The repository pane is gone — its replacement is the header picker. */
    .repo-picker {
      display: block;
    }
  }
  
  @media (max-width: 760px) {
    .workspace,
    .workspace.with-detail {
      grid-template-columns: minmax(0, 1fr);
    }
    .repos,
    .repos-splitter {
      display: none;
    }
  }

  /* Reduced motion (blueprint a11y): skeletons and status pulses must not
     animate when the user asks the OS to reduce motion. Static. */
  @media (prefers-reduced-motion: reduce) {
    .skeleton,
    .status-dot.running {
      animation: none;
    }
  }
</style>