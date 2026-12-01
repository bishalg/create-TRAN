import React from 'react';
import ReactDOM from 'react-dom/client';
import { App } from './app/App.js';
import { resolveApiBaseUrl } from './shared/api/apiUrl.js';
import { WEB_CLIENT } from './shared/api/clientIdentity.js';
import { createRemoteConfig } from './shared/lib/remoteConfig.js';
import './styles/globals.css';

// One remote configuration for the page, at the API's real address (spec 029).
const remoteConfig = createRemoteConfig({
  baseUrl: resolveApiBaseUrl(import.meta.env),
  client: WEB_CLIENT,
});

const rootElement = document.getElementById('root');
if (rootElement) {
  ReactDOM.createRoot(rootElement).render(
    <React.StrictMode>
      <App remoteConfig={remoteConfig} />
    </React.StrictMode>
  );
}
