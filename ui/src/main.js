import '@fontsource/be-vietnam-pro/400.css'
import '@fontsource/be-vietnam-pro/500.css'
import '@fontsource/be-vietnam-pro/600.css'
import '@fontsource/be-vietnam-pro/700.css'
import '@fontsource-variable/jetbrains-mono'
import { mount } from 'svelte'
import App from './App.svelte'
import './app.css'
import { look } from './look.svelte.js'

look.apply()
// Without Rolica the page still says so, in English.
look.load().catch(() => {}).then(() => mount(App, { target: document.getElementById('app') }))
