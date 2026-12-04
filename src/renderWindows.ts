import type { SourceKind } from './sourceHistory'

export type RenderWindow = '2d' | '3d' | 'model' | 'osg'

export const renderWindowLabels: Record<RenderWindow, string> = {
  '2d': '二维地图', '3d': '三维场景', model: '模型预览', osg: 'OSG 独立窗口',
}

export function renderWindowsFor(kind: SourceKind): readonly RenderWindow[] {
  switch (kind) {
    case 'xyz':
    case 'geotiff':
    case 'wms': return ['2d', '3d']
    case '3dtiles':
    case 'terrain': return ['3d']
    case 'model': return ['model']
    case 'osgb': return ['osg']
    default: return ['2d']
  }
}
