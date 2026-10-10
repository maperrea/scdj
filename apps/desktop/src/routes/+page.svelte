<script lang="ts">
  import '@scdj/ui/theme.css';
  import { App } from '@scdj/ui';
  import { tauriBackend } from '@scdj/backend/tauri';
</script>

<App backend={tauriBackend} />
