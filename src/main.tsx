import React from 'react';
import ReactDOM from 'react-dom/client';
import App from './App';
import { loadAtelierSettings } from './utils/settingsStorage';
import './styles.css';
import './studio.css';
import './design/workspace.css';
import './design/chapter.css';
import './design/automation.css';
import './design/hyperflow.css';

const initialTheme = loadAtelierSettings().appearance?.theme;
if (initialTheme) {
  document.documentElement.dataset.theme = initialTheme;
}

if (import.meta.env.PROD) {
  window.addEventListener(
    'keydown',
    event => {
      const key = event.key.toLowerCase();
      const ctrl = event.ctrlKey || event.metaKey;
      const isDevtoolsShortcut =
        event.key === 'F12' ||
        (ctrl && event.shiftKey && (key === 'i' || key === 'j')) ||
        (ctrl && key === 'u');
      const isBrowserChromeShortcut =
        event.key === 'F5' ||
        event.key === 'F3' ||
        (ctrl && (key === 'r' || key === 'p' || key === 'f' || key === 'g'));
      if (isDevtoolsShortcut || isBrowserChromeShortcut) {
        event.preventDefault();
        event.stopPropagation();
      }
    },
    true,
  );

  window.addEventListener(
    'contextmenu',
    event => {
      const target = event.target as HTMLElement | null;
      const editable = target?.closest('input, textarea, [contenteditable="true"]');
      if (!editable) {
        event.preventDefault();
      }
    },
    true,
  );
}

const root = ReactDOM.createRoot(document.getElementById('root')!);
root.render(import.meta.env.DEV ? <React.StrictMode><App /></React.StrictMode> : <App />);
