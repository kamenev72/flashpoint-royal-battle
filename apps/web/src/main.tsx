import React from 'react';
import {createRoot} from 'react-dom/client';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {ProductionHost} from './runtime/production-host';
import './styles/app.css';
import './styles/ds33.css';
const query=new QueryClient({defaultOptions:{queries:{retry:false,refetchOnWindowFocus:false}}});
const supplied=new URL(location.href).searchParams.get('api');
createRoot(document.getElementById('root')!).render(<React.StrictMode><QueryClientProvider client={query}><ProductionHost origin={location.origin} readOnlyEndpoint={supplied}/></QueryClientProvider></React.StrictMode>);
