// The layer controls, shared by the desktop ControlCard and the phone LayersPanel: the noise layers,
// the switches over them (surroundings, quiet zones, places to stay), and under Advanced the quantity
// shown and the data layers.
import DataLayersSection, { type DataLayersSectionProps } from './DataLayersSection'
import OverlayControls, { type OverlayControlsProps } from './OverlayControls'
import SourceToggles from './SourceToggles'

export interface LayerControlsBodyProps extends DataLayersSectionProps, OverlayControlsProps {
  heatmapLayers: Record<string, boolean>
  onHeatmapLayersChange: (layers: Record<string, boolean>) => void
  dividerSpacing?: 'compact' | 'comfortable'
}

export default function LayerControlsBody({
  onMetricChange, heatmapLayers, onHeatmapLayersChange,
  dataLayers, onDataLayersChange, advanced, onAdvancedChange,
  dividerSpacing = 'compact',
  ...overlays
}: LayerControlsBodyProps) {
  const divClass = dividerSpacing === 'compact'
    ? 'my-1.5 border-t border-border'
    : 'my-2 border-t border-border'

  return (
    <>
      <SourceToggles
        resting={overlays.surroundings}
        heatmapLayers={heatmapLayers}
        onHeatmapLayersChange={onHeatmapLayersChange}
      />

      <div className={divClass} />

      <OverlayControls {...overlays} />

      <div className={divClass} />

      <DataLayersSection advanced={advanced} onAdvancedChange={onAdvancedChange} metric={overlays.metric} onMetricChange={onMetricChange} dataLayers={dataLayers} onDataLayersChange={onDataLayersChange} />
    </>
  )
}
