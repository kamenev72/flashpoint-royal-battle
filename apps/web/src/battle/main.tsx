// Entry of the standalone Battle page (battle.html): its own React root, no ProductionHost.
import React from 'react';
import {createRoot} from 'react-dom/client';
import {BattleApp} from './battle-app';
import '../styles/app.css';
import './battle.css';

createRoot(document.getElementById('root')!).render(<React.StrictMode><BattleApp search={location.search}/></React.StrictMode>);
