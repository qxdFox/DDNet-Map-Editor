// Moves tees through random maps with DDNet's own code and prints a hash of where they are.
// `tests/reference.rs` does the same with the port, so both have to ask for the same random numbers
// in the same order. See README.md for how to run it.

#include <base/dbg.h>
#include <base/mem.h>
#include <base/str.h>

#include <engine/shared/config.h>

#include <game/collision.h>
#include <game/gamecore.h>
#include <game/layers.h>
#include <game/mapitems.h>

#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>

CConfig g_Config;

// The few functions of DDNet's base that the physics use
void dbg_assert_imp(const char *pFile, int Line, const char *pFormat, ...)
{
	fprintf(stderr, "%s:%d: %s\n", pFile, Line, pFormat);
	exit(1);
}
int str_length(const char *pStr) { return (int)strlen(pStr); }
int str_comp_nocase(const char *pA, const char *pB) { return _stricmp(pA, pB); }
bool str_utf8_check(const char *) { return true; }
#undef str_format
int str_format(char *pBuf, int Size, const char *pFormat, ...)
{
	va_list Args;
	va_start(Args, pFormat);
	const int Length = vsnprintf(pBuf, Size, pFormat, Args);
	va_end(Args);
	return Length;
}

static const int WIDTH = 60, HEIGHT = 40, TEES = 4, TICKS = 2000;

static uint64_t s_State;
static int Random(int Below)
{
	s_State ^= s_State >> 12;
	s_State ^= s_State << 25;
	s_State ^= s_State >> 27;
	return (int)((s_State * 0x2545F4914F6CDD1Dull >> 32) % (unsigned)Below);
}

// The order in which C++ evaluates arguments is not defined, so these do it one by one.
static vec2 RandomPosition()
{
	const int x = 80 + Random((WIDTH - 5) * 32);
	const int y = 80 + Random((HEIGHT - 5) * 32);
	return vec2(x, y);
}
static vec2 RandomVelocity()
{
	const float x = (Random(20001) - 10000) / 100.0f;
	const float y = (Random(20001) - 10000) / 100.0f;
	return vec2(x, y);
}

static uint64_t s_Hash;
static void Hash(int Value)
{
	for(int i = 0; i < 4; i++)
		s_Hash = (s_Hash ^ ((unsigned)Value >> (i * 8) & 0xff)) * 0x100000001b3ull;
}
static void Hash(vec2 Value)
{
	int aBits[2];
	memcpy(aBits, &Value, sizeof(aBits));
	Hash(aBits[0]);
	Hash(aBits[1]);
}

static const unsigned char ROTATIONS[] = {0, 8, 3, 11, 1, 2, 9, 10};

static void Run(int Seed, bool Verbose)
{
	s_State = 0x9E3779B97F4A7C15ull * (uint64_t)(Seed + 1);
	s_Hash = 0xcbf29ce484222325ull;

	static CTile s_aGame[WIDTH * HEIGHT], s_aFront[WIDTH * HEIGHT];
	static CTeleTile s_aTele[WIDTH * HEIGHT];
	static CSwitchTile s_aSwitch[WIDTH * HEIGHT];
	mem_zero(s_aGame, sizeof(s_aGame));
	mem_zero(s_aFront, sizeof(s_aFront));
	mem_zero(s_aTele, sizeof(s_aTele));
	mem_zero(s_aSwitch, sizeof(s_aSwitch));

	static const unsigned char GAME[] = {1, 1, 1, 3, 3, 6, 60, 60, 61, 62, 66, 67};
	static const unsigned char FRONT[] = {5, 5, 6, 60, 61, 62, 66, 67, 67};
	static const unsigned char TELE[] = {15, 15, 27, 26};
	for(int y = 0; y < HEIGHT; y++)
	{
		for(int x = 0; x < WIDTH; x++)
		{
			const int i = y * WIDTH + x;
			if(x < 2 || y < 2 || x >= WIDTH - 2 || y >= HEIGHT - 2)
			{
				s_aGame[i].m_Index = Random(4) ? TILE_SOLID : TILE_NOHOOK;
				continue;
			}
			if(Random(100) < 14)
			{
				s_aGame[i].m_Index = GAME[Random(12)];
				s_aGame[i].m_Flags = ROTATIONS[Random(8)];
			}
			if(Random(100) < 7)
			{
				s_aFront[i].m_Index = FRONT[Random(9)];
				s_aFront[i].m_Flags = ROTATIONS[Random(8)];
			}
			if(Random(100) < 2)
			{
				s_aTele[i].m_Type = TELE[Random(4)];
				s_aTele[i].m_Number = 1 + Random(3);
			}
			if(Random(100) < 3)
			{
				s_aSwitch[i].m_Type = TILE_SWITCHOPEN;
				s_aSwitch[i].m_Number = 1 + Random(5);
			}
		}
	}
	// Longer walls and floors, to walk, jump and hook on
	for(int n = 0; n < 25; n++)
	{
		const int Length = 3 + Random(12), Down = Random(2), Index = Random(4) ? TILE_SOLID : TILE_NOHOOK;
		const int X = Random(WIDTH - 16), Y = Random(HEIGHT - 16);
		for(int i = 0; i < Length; i++)
			s_aGame[(Down ? Y + i : Y) * WIDTH + (Down ? X : X + i)].m_Index = Index;
	}

	CLayers Layers;
	mem_zero(&Layers.m_Layer, sizeof(Layers.m_Layer));
	Layers.m_Layer.m_Width = WIDTH;
	Layers.m_Layer.m_Height = HEIGHT;
	Layers.m_Layer.m_Data = 0;
	Layers.m_Layer.m_Front = 1;
	Layers.m_Layer.m_Tele = 2;
	Layers.m_Layer.m_Switch = 3;
	Layers.m_Map.m_apData[0] = s_aGame;
	Layers.m_Map.m_apData[1] = s_aFront;
	Layers.m_Map.m_apData[2] = s_aTele;
	Layers.m_Map.m_apData[3] = s_aSwitch;
	mem_zero(&g_Config, sizeof(g_Config));
	g_Config.m_SvOldTeleportHook = Random(4) == 0;
	CCollision Collision;
	Collision.Init(&Layers);

	static const unsigned char DOORS[] = {60, 61, 62};
	for(int n = 0; n < 60; n++)
	{
		const float x = Random(WIDTH) * 32 + 16, y = Random(HEIGHT) * 32 + 16;
		const int Index = DOORS[Random(3)], Flags = ROTATIONS[Random(8)];
		Collision.SetDoorCollisionAt(x, y, Index, Flags, Random(6));
	}

	CTuningParams Tuning;
	if(Random(3) == 0)
	{
		Tuning.Set("ground_elasticity_x", Random(120) / 100.0f);
		Tuning.Set("ground_elasticity_y", Random(120) / 100.0f);
		Tuning.Set("gravity", Random(100) / 100.0f);
		Tuning.Set("hook_length", 200 + Random(600));
		Tuning.Set("hook_drag_speed", 10 + Random(60));
		Tuning.Set("hook_duration", Random(200) / 100.0f);
		Tuning.Set("player_collision", Random(4) != 0);
		Tuning.Set("player_hooking", Random(4) != 0);
	}

	CPrng Prng;
	uint64_t aSeed[2] = {(uint64_t)Seed, 7};
	Prng.Seed(aSeed);
	CWorldCore World;
	World.m_pPrng = &Prng;
	World.InitSwitchers(Collision.m_HighestSwitchNumber);
	CTeamsCore Teams;
	CCharacterCore aCores[TEES];
	for(int i = 0; i < TEES; i++)
	{
		aCores[i].m_LeftWall = false;
		aCores[i].m_Reset = false;
		aCores[i].m_Direction = aCores[i].m_Angle = aCores[i].m_Colliding = 0;
		mem_zero(&aCores[i].m_Input, sizeof(aCores[i].m_Input));
		aCores[i].Init(&World, &Collision, &Teams);
		aCores[i].Reset();
		aCores[i].m_Id = i;
		aCores[i].m_Tuning = Tuning;
		aCores[i].m_Pos = RandomPosition();
		World.m_apCharacters[i] = &aCores[i];
	}

	for(int Tick = 1; Tick <= TICKS; Tick++)
	{
		for(int i = 0; i < TEES; i++)
		{
			CCharacterCore &Core = aCores[i];
			if(Random(8) == 0)
				Core.m_Input.m_Direction = Random(3) - 1;
			if(Random(6) == 0)
				Core.m_Input.m_Jump = Random(2);
			if(Random(12) == 0)
				Core.m_Input.m_Hook = Random(3) != 0;
			if(Random(5) == 0)
			{
				Core.m_Input.m_TargetX = Random(801) - 400;
				Core.m_Input.m_TargetY = Random(801) - 400;
				// Often at somebody else, to hook and touch each other more
				if(Random(2) == 0)
				{
					const vec2 To = aCores[Random(TEES)].m_Pos - Core.m_Pos;
					Core.m_Input.m_TargetX = (int)To.x;
					Core.m_Input.m_TargetY = (int)To.y;
				}
				if(Core.m_Input.m_TargetX == 0 && Core.m_Input.m_TargetY == 0)
					Core.m_Input.m_TargetY = -1;
			}
			if(Random(300) == 0)
				Core.m_Pos = RandomPosition();
			// Close to somebody, so that hooks can reach several tees at once
			if(Random(150) == 0)
			{
				const vec2 Close = aCores[Random(TEES)].m_Pos;
				const int x = Random(121) - 60;
				const int y = Random(121) - 60;
				Core.m_Pos = Close + vec2(x, y);
			}
			if(Random(150) == 0)
				Core.m_Vel = RandomVelocity();
			if(Random(1500) == 0)
				Core.m_Vel *= 1000.0f;
			if(Random(400) == 0)
			{
				Core.m_Solo = Random(4) == 0;
				Teams.SetSolo(i, Core.m_Solo);
				Core.m_CollisionDisabled = Random(4) == 0;
				Core.m_HookHitDisabled = Random(4) == 0;
				Core.m_Super = Random(8) == 0;
				Teams.Team(i, Core.m_Super ? (int)TEAM_SUPER : Random(6) / 5);
				Core.m_Jumps = Random(5) - 1;
			}
		}
		if(Random(50) == 0 && !World.m_vSwitchers.empty())
		{
			const int Number = Random((int)World.m_vSwitchers.size());
			World.m_vSwitchers[Number].m_aStatus[0] ^= true;
		}

		for(auto &Core : aCores)
			Core.Tick(true);
		for(auto &Core : aCores)
		{
			Core.Move();
			Core.Quantize();
		}

		for(int i = 0; i < TEES; i++)
		{
			const CCharacterCore &Core = aCores[i];
			Hash(Core.m_Pos);
			Hash(Core.m_Vel);
			Hash(Core.m_HookPos);
			Hash(Core.m_HookDir);
			Hash(Core.m_HookState);
			Hash(Core.m_HookTick);
			Hash(Core.HookedPlayer());
			Hash(Core.m_Jumped);
			Hash(Core.m_JumpedTotal);
			Hash(Core.m_Angle);
			Hash(Core.m_Colliding);
			Hash(Core.m_LeftWall);
			Hash(Core.m_TriggeredEvents);
			if(Verbose)
				printf("%d.%d pos %g %g vel %g %g hook %d at %g %g dir %g %g tick %d player %d jumped %d/%d angle %d wall %d/%d events %d\n",
					Tick, i, Core.m_Pos.x, Core.m_Pos.y, Core.m_Vel.x, Core.m_Vel.y, Core.m_HookState,
					Core.m_HookPos.x, Core.m_HookPos.y, Core.m_HookDir.x, Core.m_HookDir.y, Core.m_HookTick,
					Core.HookedPlayer(), Core.m_Jumped, Core.m_JumpedTotal, Core.m_Angle, Core.m_Colliding,
					Core.m_LeftWall, Core.m_TriggeredEvents);
		}
	}
	if(!Verbose)
		printf("%016llx\n", (unsigned long long)s_Hash);
}

// Without arguments: a hash for each of the maps. With a number: every tick of that map.
int main(int NumArgs, char **ppArgs)
{
	if(NumArgs > 1)
		Run(atoi(ppArgs[1]), true);
	else
		for(int Seed = 0; Seed < 100; Seed++)
			Run(Seed, false);
	return 0;
}
