import { cloneElement, isValidElement, useEffect, useId, useRef } from 'react'
import type { ButtonHTMLAttributes, ReactNode } from 'react'
import { ArrowUpRight, Check, ChevronRight, CircleAlert, Database, FileText, Monitor, Box, CodeXml, Search, X } from 'lucide-react'
import type { LucideIcon } from 'lucide-react'
import type { SourceKind } from '../domain/model'
import { href } from '../app/store'

export function Button({ children, icon: Icon, tone = 'default', className = '', ...props }: ButtonHTMLAttributes<HTMLButtonElement> & { icon?: LucideIcon; tone?: 'default' | 'primary' | 'ghost' | 'danger' }) {
  return <button type="button" className={`button ${tone} ${className}`} {...props}>{Icon && <Icon size={16} aria-hidden/>}{children}</button>
}
export function LinkButton({ to, children, icon: Icon, primary = false }: { to: string; children: ReactNode; icon?: LucideIcon; primary?: boolean }) {
  return <a className={`button ${primary ? 'primary' : 'default'}`} href={href(to)}>{Icon && <Icon size={16} aria-hidden/>}{children}</a>
}
export function IconButton({ icon: Icon, label, onClick }: { icon: LucideIcon; label: string; onClick: () => void }) {
  return <button type="button" className="icon-button" aria-label={label} title={label} onClick={onClick}><Icon size={17} aria-hidden/></button>
}
export function Badge({ children, tone = 'neutral' }: { children: ReactNode; tone?: string }) {
  return <span className={`badge ${tone}`}>{children}</span>
}
export function PageHeader({ title, description, meta, actions, children }: { title: string; description: string; meta?: ReactNode; actions?: ReactNode; children?: ReactNode }) {
  return <header className="page-header">
    <div className="heading-row"><div className="heading-text">{meta && <div className="heading-meta">{meta}</div>}<h1>{title}</h1><p>{description}</p></div>{actions && <div className="actions">{actions}</div>}</div>
    {children}
  </header>
}
export function Panel({ title, icon: Icon, action, children, className = '' }: { title?: string; icon?: LucideIcon; action?: ReactNode; children: ReactNode; className?: string }) {
  return <section className={`panel ${className}`}>{title && <header className="panel-header"><h2>{Icon && <Icon size={17} aria-hidden/>}{title}</h2>{action}</header>}{children}</section>
}
export function Tabs({ items, current, onChange, label }: { items: { id: string; label: string; icon?: LucideIcon }[]; current: string; onChange: (id: string) => void; label: string }) {
  return <div className="tabs" aria-label={label} role="group">{items.map(({ id, label, icon: Icon }) =>
    <button type="button" key={id} aria-pressed={current === id} className={current === id ? 'selected' : ''} onClick={() => onChange(id)}>{Icon && <Icon size={15} aria-hidden/>}{label}</button>)}</div>
}
export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return <div className="empty"><CircleAlert size={22} aria-hidden/><strong>{title}</strong>{children && <div>{children}</div>}</div>
}
export function SearchBox({ label, value, onChange, placeholder = label, className = '' }: { label: string; value: string; onChange: (text: string) => void; placeholder?: string; className?: string }) {
  return <label className={`search-box ${className}`}><Search size={16} aria-hidden/><input type="search" aria-label={label} placeholder={placeholder} value={value} onChange={event => onChange(event.target.value)}/></label>
}
export function Field({ label, children, hint }: { label: string; children: ReactNode; hint?: string }) {
  const id = useId()
  const input = isValidElement<{ 'aria-labelledby'?: string; 'aria-describedby'?: string }>(children)
    ? cloneElement(children, { 'aria-labelledby': id, 'aria-describedby': hint ? id + '-hint' : undefined }) : children
  return <label className="field"><span id={id}>{label}</span>{input}{hint && <small id={id + '-hint'}>{hint}</small>}</label>
}
export function Notice({ children, tone = 'blue' }: { children: ReactNode; tone?: string }) {
  return <div role={tone === 'red' ? 'alert' : undefined} className={`notice ${tone}`}>{tone === 'green' ? <Check size={17} aria-hidden/> : <CircleAlert size={17} aria-hidden/>}<div>{children}</div></div>
}
export function Modal({ title, children, close, actions }: { title: string; children: ReactNode; close: () => void; actions?: ReactNode }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const titleId = useId()
  useEffect(() => { dialog.current?.showModal() }, [])
  return <dialog className="modal" ref={dialog} aria-labelledby={titleId} onCancel={event => { event.preventDefault(); close() }} onClick={event => { if (event.target === event.currentTarget) close() }}>
    <div className="dialog-inner"><header><h2 id={titleId}>{title}</h2><IconButton icon={X} label="閉じる" onClick={close}/></header><div className="dialog-body">{children}</div>
      <footer><Button onClick={close}>キャンセル</Button>{actions}</footer></div>
  </dialog>
}
export function SourceIcon({ kind, size = 16 }: { kind: SourceKind; size?: number }) {
  const Component = { 画面: Monitor, Java: CodeXml, 設計書: FileText, DB: Database, 共通部品: Box }[kind]
  return <Component size={size} aria-hidden/>
}
export function Jump({ to, children, icon: Icon }: { to: string; children: ReactNode; icon?: LucideIcon }) {
  return <a className="jump" href={href(to)}>{Icon && <Icon size={15} aria-hidden/>}<span>{children}</span><ChevronRight size={15} aria-hidden/></a>
}
export function TextLink({ to, children }: { to: string; children: ReactNode }) {
  return <a className="text-link" href={href(to)}>{children}<ArrowUpRight size={14} aria-hidden/></a>
}
export function download(name: string, content: string, type = 'text/plain') {
  const url = URL.createObjectURL(new Blob([content], { type }))
  const element = document.createElement('a')
  element.href = url
  element.download = name
  element.click()
  window.setTimeout(() => URL.revokeObjectURL(url), 30000)
}
export function Diff({ before, after }: { before: string; after: string }) {
  const old = before.split('\n'), current = after.split('\n')
  let start = 0
  while (start < old.length && start < current.length && old[start] === current[start]) start++
  let end = 0
  while (end < old.length - start && end < current.length - start && old[old.length - end - 1] === current[current.length - end - 1]) end++
  if (before === after) return <Notice>差分はありません。</Notice>
  return <pre className="code diff">{old.slice(Math.max(0, start - 2), start).map((line, i) => <span key={`p${i}`}>  {line}{'\n'}</span>)}
    {old.slice(start, old.length - end).map((line, i) => <span className="removed" key={`r${i}`}>− {line}{'\n'}</span>)}
    {current.slice(start, current.length - end).map((line, i) => <span className="added" key={`a${i}`}>+ {line}{'\n'}</span>)}
    {current.slice(current.length - end, current.length - end + 2).map((line, i) => <span key={`s${i}`}>  {line}{'\n'}</span>)}</pre>
}
