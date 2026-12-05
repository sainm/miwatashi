import { createContext, useContext, useEffect, useState } from 'react'
import type { Dispatch, ReactNode, SetStateAction } from 'react'
import type { Engine, Project, State } from '../domain/model'
import { projectContext } from '../domain/model'
import { initialState } from '../demo/fixtures'

const key = 'investigation-platform-demo-v1'
const RouteContext = createContext({ path: '/chat', query: new URLSearchParams() })

export const href = (path: string) => '#' + path
export const go = (path: string) => { window.location.hash = href(path) }
function getRoute() {
  const [path, ...query] = window.location.hash.replace(/^#/, '').split('?')
  return { path: path || '/dashboard', query: new URLSearchParams(query.join('?')) }
}
function load() {
  try {
    const stored = localStorage.getItem(key)
    if (stored) {
      const state: State = JSON.parse(stored)
      if (state.projects?.length && state.runs && state.assets && state.settings) return { ...state, market: state.market ?? [] }
    }
  } catch { /* local demo can start with fixtures */ }
  return initialState()
}

type Store = {
  state: State; setState: Dispatch<SetStateAction<State>>; project: Project; engine: Engine; context: ReturnType<typeof projectContext>;
  notify: (text: string) => void; selectProject: (id: string) => void; updateProject: (item: Project) => void;
}
const Data = createContext<Store | null>(null)
export const useRoute = () => useContext(RouteContext)
export function useStore() {
  const value = useContext(Data)
  if (!value) throw new Error('Data provider is missing')
  return value
}
export function Provider({ children }: { children: ReactNode }) {
  const [state, setState] = useState(load)
  const [route, setRoute] = useState(getRoute)
  const [notice, notify] = useState('')
  const [saveError, setSaveError] = useState(false)
  useEffect(() => {
    try { localStorage.setItem(key, JSON.stringify(state)); setSaveError(false) }
    catch { setSaveError(true) }
  }, [state])
  useEffect(() => {
    const change = () => { setRoute(getRoute()); window.scrollTo(0, 0) }
    window.addEventListener('hashchange', change)
    return () => window.removeEventListener('hashchange', change)
  }, [])
  useEffect(() => {
    if (!notice) return
    const timeout = window.setTimeout(() => notify(''), 4000)
    return () => window.clearTimeout(timeout)
  }, [notice])
  const project = state.projects.find(item => item.id === state.projectId) ?? state.projects[0]
  const engine = state.engines.find(item => item.id === project.engineId) ?? state.engines[0]
  const selectProject = (id: string) => setState(old => ({ ...old, projectId: id }))
  const updateProject = (item: Project) => setState(old => ({ ...old, projects: old.projects.map(project => project.id === item.id ? item : project) }))
  return <Data.Provider value={{ state, setState, project, engine, context: projectContext(state, project), notify, selectProject, updateProject }}>
    <RouteContext.Provider value={route}>{children}</RouteContext.Provider>
    {notice && <div className="toast" role="status"><span className="dot"/>{notice}<button className="plain" aria-label="通知を閉じる" onClick={() => notify('')}>×</button></div>}
    {saveError && <div className="storage-error" role="alert">ブラウザーに保存できません。変更は現在のタブにのみ保持されます。</div>}
  </Data.Provider>
}
