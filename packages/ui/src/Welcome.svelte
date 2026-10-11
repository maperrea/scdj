<script lang="ts">
  import type { LoginMethod } from '@scdj/types';
  import Icon from './Icon.svelte';

  interface Props {
    loggingIn: boolean;
    loginMessage: string | null;
    onlogin: (method: LoginMethod) => void;
    onbrowse: (profile: string) => void;
    /** Shown when there's a library to go back to. */
    onback?: () => void;
  }

  let { loggingIn, loginMessage, onlogin, onbrowse, onback }: Props = $props();
  let profile = $state('');

  function browse(e: SubmitEvent) {
    e.preventDefault();
    if (profile.trim()) onbrowse(profile.trim());
  }
</script>

<div class="welcome">
  <div class="card">
    <div class="logo"></div>
    <h1>Your SoundCloud library, for DJs</h1>
    <p>
      Log in to see your likes and playlists, preview tracks, and download originals where the artist allows
      it.
    </p>

    <button class="primary" onclick={() => onlogin('window')} disabled={loggingIn}>
      <Icon name="login" size={16} />
      {loggingIn ? 'Waiting for your login…' : 'Log in to SoundCloud'}
    </button>
    {#if loginMessage}
      <p class="progress">{loginMessage}</p>
    {:else}
      <p class="note">
        Opens SoundCloud's sign-in page in a ScDJ window. ScDJ keeps only the login cookie, in your system
        keychain; the window forgets everything else when it closes.
      </p>
      <button class="link" onclick={() => onlogin('browser')} disabled={loggingIn}>
        Already logged in to soundcloud.com in Firefox? Use that login
      </button>
    {/if}

    <div class="or"><span>or</span></div>
    <form onsubmit={browse}>
      <input bind:value={profile} placeholder="Browse a public profile (URL or name)" spellcheck="false" />
      <button type="submit" disabled={!profile.trim()}>Browse</button>
    </form>
    {#if onback}
      <button class="link back" onclick={onback}>Back to your library</button>
    {/if}
  </div>
</div>

<style>
  .link {
    background: none;
    border: none;
    padding: 0;
    margin: 0 0 4px;
    color: var(--accent);
    font-size: 12px;
    cursor: pointer;
  }
  .link:hover:not(:disabled) {
    text-decoration: underline;
  }
  .back {
    margin-top: 6px;
    color: var(--text-dim);
  }
  .link:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .welcome {
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
  }
  .card {
    max-width: 440px;
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 14px;
  }
  .logo {
    width: 64px;
    height: 64px;
    border-radius: 50%;
    background:
      radial-gradient(circle, var(--bg) 0 18%, transparent 19%),
      repeating-radial-gradient(circle, var(--accent) 0 6px, #ff4d00 7px 8px);
    box-shadow: 0 8px 32px rgba(255, 106, 26, 0.25);
  }
  h1 {
    margin: 4px 0 0;
    font-size: 22px;
  }
  p {
    margin: 0;
    color: var(--text-dim);
    line-height: 1.5;
  }
  .note {
    font-size: 12px;
    color: var(--text-faint);
  }
  .progress {
    color: var(--accent);
  }
  .primary {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 18px;
    border: none;
    border-radius: var(--radius);
    background: var(--accent);
    color: #fff;
    font-weight: 600;
    font-size: 14px;
    cursor: pointer;
  }
  .primary:disabled {
    opacity: 0.7;
    cursor: progress;
  }
  .or {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--text-faint);
    font-size: 12px;
  }
  .or::before,
  .or::after {
    content: '';
    flex: 1;
    height: 1px;
    background: var(--border);
  }
  form {
    width: 100%;
    display: flex;
    gap: 8px;
  }
  input {
    flex: 1;
    padding: 9px 12px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev);
    outline: none;
  }
  input:focus {
    border-color: var(--accent);
  }
  form button {
    padding: 0 14px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    cursor: pointer;
  }
  form button:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
