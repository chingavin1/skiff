import { mount } from 'svelte';
import App from './App.svelte';
import { installMock } from './mock.js';
import './styles.css';

// Screenshot mode: ?mock=1 stubs the Tauri bridge so the real UI renders in
// a plain browser (README / GitHub-page captures). Never active by default.
if (new URLSearchParams(window.location.search).has('mock')) {
  installMock();
}

const app = mount(App, { target: document.getElementById('app') });

export default app;
