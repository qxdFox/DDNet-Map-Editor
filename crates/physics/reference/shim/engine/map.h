// Replaces DDNet's header: the test makes up its maps, so nothing is loaded.
#pragma once

class IMap
{
public:
	void *m_apData[6];
	void *GetData(int Index) { return m_apData[Index]; }
};
