import { createRoot } from 'react-dom/client';
import '@openbot/ui';
import './styles/workspace.css';
import { App } from './App';

const container = document.getElementById('root');
if (!container) throw new Error('missing #root');

createRoot(container).render(<App />);
