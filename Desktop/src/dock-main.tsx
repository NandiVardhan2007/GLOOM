import React from 'react'
import ReactDOM from 'react-dom/client'
import Dock from './Dock'
import { crashRecovery } from './crashRecovery'
import './Dock.css'

document.addEventListener('contextmenu', (e) => e.preventDefault());

ReactDOM.createRoot(document.getElementById('root') as HTMLElement, crashRecovery).render(
  <React.StrictMode>
    <Dock />
  </React.StrictMode>,
)
