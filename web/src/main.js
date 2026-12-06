import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';

mount(App, { target: document.getElementById('app') });

// a link that makes a passkey (#setup=…, #invite=…) pasted into an open tab: read it afresh
window.addEventListener('hashchange', () => {
	if (/(^|[#&])(invite|setup)=/.test(location.hash)) location.reload();
});
