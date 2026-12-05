import { Activity } from 'lucide-react'
import { appMode, modeHref } from './mode'
import { modeGate } from './strings'
import { Notice, PageHeader, Panel } from '../ui/components'

export function ModeGate({ title, description, path }: { title: string; description: string; path: string }) {
  const other = appMode === 'product' ? 'demo' : 'product'
  return <>
    <PageHeader title={title} description={description}/>
    <Panel title={modeGate.title} icon={Activity}>
      <div className="panel-body">
        <p>{modeGate.body}</p>
        <Notice>{modeGate.hint}</Notice>
        <p><a className="button primary" href={modeHref(other, path)}>{other === 'product' ? modeGate.toProduct : modeGate.toDemo}</a></p>
      </div>
    </Panel>
  </>
}
