import '@fontsource-variable/jetbrains-mono';
import '@fontsource-variable/open-sans';
import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';

export default mount(App, { target: document.getElementById('app')! });
