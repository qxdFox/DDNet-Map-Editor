// Replaces DDNet's header: only the physics layers, without a map file around them.
#pragma once

#include <engine/map.h>

#include <game/mapitems.h>

class CLayers
{
public:
	IMap m_Map;
	CMapItemLayerTilemap m_Layer;

	IMap *Map() const { return const_cast<IMap *>(&m_Map); }
	CMapItemLayerTilemap *GameLayer() const { return const_cast<CMapItemLayerTilemap *>(&m_Layer); }
	CMapItemLayerTilemap *FrontLayer() const { return GameLayer(); }
	CMapItemLayerTilemap *TeleLayer() const { return GameLayer(); }
	CMapItemLayerTilemap *SpeedupLayer() const { return nullptr; }
	CMapItemLayerTilemap *SwitchLayer() const { return GameLayer(); }
	CMapItemLayerTilemap *TuneLayer() const { return nullptr; }
};
