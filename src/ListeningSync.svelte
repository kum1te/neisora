<script lang="ts">
 import {onMount} from 'svelte';
 import {listen,type UnlistenFn} from '@tauri-apps/api/event';
 import {invoke} from './backend';
 let {authenticated=false}:{authenticated?:boolean}=$props();
 type Sync={enabled:boolean;state:'waiting'|'sent'|'failed'};
 let sync=$state<Sync|null>(null),busy=$state(false),error=$state('');
 onMount(()=>{let alive=true,revision=0,off:UnlistenFn|undefined;void(async()=>{const fn=await listen<Sync>('listening-sync',e=>{revision++;if(alive)sync=e.payload;});if(!alive){fn();return;}off=fn;const current=revision;const value=await invoke<Sync>('listening_sync');if(alive&&current===revision)sync=value;})().catch(()=>{if(alive)error='Не удалось прочитать настройку';});return()=>{alive=false;off?.();};});
 async function toggle(){if(!sync||busy)return;busy=true;error='';try{sync=await invoke<Sync>('set_listening_sync',{enabled:!sync.enabled});}catch{error='Не удалось сохранить настройку';}finally{busy=false;}}
</script>
<div class="listening-sync">
 <div class="sync-row"><div><strong>Учитывать прослушивания в YouTube Music</strong><p>Отправлять фактически прослушанные отрезки в свой аккаунт для истории и рекомендаций. Локальные файлы не отправляются.</p></div><button class="toggle-switch" role="switch" aria-label="Учитывать прослушивания в YouTube Music" aria-checked={sync?.enabled??false} disabled={!sync||busy} onclick={toggle}><span></span></button></div>
 {#if error}<p class="sync-status error" role="alert">{error}</p>{:else if sync?.enabled}<p class="sync-status" role="status">{!authenticated?'Для синхронизации войди в аккаунт.':sync.state==='sent'?'Данные прослушивания отправлены в YouTube.':sync.state==='failed'?'YouTube пока не принял данные. Проверь подключение и вход в аккаунт.':'Ожидаем воспроизведения трека YouTube Music.'}</p>{/if}
</div>
<style>
 .listening-sync{margin-top:22px;padding-top:20px;border-top:1px solid var(--line)}.sync-row{display:flex;align-items:center;gap:24px}.sync-row>div{flex:1;min-width:0}.sync-row strong{font-size:13px;font-weight:500;color:var(--text)}.sync-row p,.sync-status{font-size:12px;line-height:1.8;color:var(--muted);margin:6px 0 0}.sync-status{color:var(--accent);margin-top:10px}.error{color:#ffaaaa}.toggle-switch{flex-shrink:0;position:relative;width:44px;height:26px;border-radius:20px;background:var(--line);padding:3px;transition:background .18s}.toggle-switch span{display:block;width:20px;height:20px;border-radius:50%;background:var(--muted);transition:transform .18s,background .18s}.toggle-switch[aria-checked=true]{background:var(--accent)}.toggle-switch[aria-checked=true] span{transform:translateX(18px);background:var(--bg)}.toggle-switch:disabled{opacity:.5}@media(prefers-reduced-motion:reduce){.toggle-switch,.toggle-switch span{transition:none}}
</style>
