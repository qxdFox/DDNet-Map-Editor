// Runs DDNet's own server without a network on a map and the input for it, both written by
// `tests/tiles.rs`, and prints a hash of everything that happened. See the README.

#include <engine/engine.h>
#include <engine/http.h>
#include <engine/kernel.h>
#include <engine/server/databases/connection_pool.h>
#include <engine/server/register.h>
#include <engine/server/server.h>
#include <engine/shared/config.h>
#include <engine/storage.h>

#include <generated/protocol.h>

#include <algorithm>
#include <bitset>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <vector>

// Some of what is compared is not public.
#define private public
#define protected public
#include <game/server/entities/character.h>
#include <game/server/entities/door.h>
#include <game/server/entities/projectile.h>
#include <game/server/gamecontext.h>
#include <game/server/gamecontroller.h>
#include <game/server/player.h>
#include <game/server/teams.h>
#undef private
#undef protected
#include <game/version.h>

#include <cstdio>
#include <cstdlib>
#include <cstring>

static const int TEES = 4;

bool IsInterrupted()
{
	return false;
}

// The current tick is only for the server itself to change.
struct COpenServer : CServer
{
	using IServer::m_CurrentGameTick;
};

static uint64_t s_Hash = 0xcbf29ce484222325;

static void Add(int Value)
{
	for(int i = 0; i < 4; i++)
		s_Hash = (s_Hash ^ ((unsigned)Value >> (8 * i) & 0xff)) * 0x100000001b3;
}

static void Add(vec2 Value)
{
	int aBits[2];
	memcpy(aBits, &Value.x, 4);
	memcpy(aBits + 1, &Value.y, 4);
	Add(aBits[0]);
	Add(aBits[1]);
}

static void Join(CServer *pServer, int Id)
{
	CServer::NewClientCallback(Id, pServer, false);
	auto &Client = pServer->m_aClients[Id];
	Client.m_DebugDummy = true;
	Client.m_DebugDummyAddr.type = NETTYPE_IPV6;
	Client.m_DebugDummyAddr.ip[0] = 0xfd;
	Client.m_DebugDummyAddr.ip[15] = Id;
	Client.m_DebugDummyAddr.port = 1024 + Id;
	str_copy(Client.m_aDebugDummyAddrString.data(), "[fd00::1]:1024", Client.m_aDebugDummyAddrString.size());
	str_copy(Client.m_aDebugDummyAddrStringNoPort.data(), "[fd00::1]", Client.m_aDebugDummyAddrStringNoPort.size());
	pServer->GameServer()->OnClientConnected(Id, nullptr);
	Client.m_State = CServer::CClient::STATE_INGAME;
	Client.m_DDNetVersion = DDNET_VERSION_NUMBER;
	Client.m_GotDDNetVersionPacket = true;
	Client.m_DDNetVersionSettled = true;
	char aName[16];
	str_format(aName, sizeof(aName), "tee %d", Id);
	pServer->SetClientName(Id, aName);
	pServer->GameServer()->OnClientEnter(Id);
}

int main(int argc, const char **argv)
{
	const char *pFolder = argv[1], *pNumber = argv[2];
	const bool Watch = argc > 3;

	CServer *pServer = CreateServer();
	IKernel *pKernel = IKernel::Create();
	pKernel->RegisterInterface(pServer);
	IEngine *pEngine = CreateTestEngine(GAME_NAME);
	pKernel->RegisterInterface(pEngine);
	pKernel->RegisterInterface(CreateTempStorage(pFolder, 1, argv).release(), false);
	IConsole *pConsole = CreateConsole(CFGFLAG_SERVER | CFGFLAG_ECON).release();
	pKernel->RegisterInterface(pConsole);
	IConfigManager *pConfigManager = CreateConfigManager();
	pKernel->RegisterInterface(pConfigManager);
	IEngineHttp *pHttp = CreateEngineHttp();
	pKernel->RegisterInterface(pHttp);
	pKernel->RegisterInterface(static_cast<IHttp *>(pHttp), false);
	IEngineAntibot *pAntibot = CreateEngineAntibot();
	pKernel->RegisterInterface(pAntibot);
	pKernel->RegisterInterface(static_cast<IAntibot *>(pAntibot), false);
	IGameServer *pGameServer = CreateGameServer();
	pKernel->RegisterInterface(pGameServer);
	pEngine->Init();
	pConsole->Init();
	pConfigManager->Init();
	pServer->RegisterCommands();
	pServer->m_RunServer = CServer::RUNNING;
	pServer->m_AuthManager.Init();
	if(!pServer->LoadMap(pNumber))
		return 1;
	for(auto &Client : pServer->m_aClients)
	{
		Client.m_HasPersistentData = false;
		Client.m_pPersistentData = malloc(pGameServer->PersistentClientDataSize());
	}
	pServer->Antibot()->Init();
	pGameServer->OnInit(nullptr);

	CGameContext *pGame = (CGameContext *)pGameServer;
	uint64_t aSeed[2] = {(uint64_t)atoi(pNumber), 7};
	pGame->m_World.m_Core.m_pPrng->Seed(aSeed);
	// The same tick numbers as in the port
	((COpenServer *)pServer)->m_CurrentGameTick = 0;
	for(int i = 0; i < TEES; i++)
		Join(pServer, i);

	char aPath[1024];
	str_format(aPath, sizeof(aPath), "%s/%s.txt", pFolder, pNumber);
	FILE *pScript = fopen(aPath, "rb");
	CNetObj_PlayerInput aInputs[TEES] = {};
	char aWhat[16];
	int Id;
	float aValues[5];
	while(fscanf(pScript, "%15s %d %f %f %f %f %f", aWhat, &Id, aValues, aValues + 1, aValues + 2, aValues + 3, aValues + 4) == 7)
	{
		CCharacter *pCharacter = pGame->GetPlayerChar(Id);
		if(!strcmp(aWhat, "input"))
		{
			aInputs[Id].m_Direction = (int)aValues[0];
			aInputs[Id].m_Jump = (int)aValues[1];
			aInputs[Id].m_Hook = (int)aValues[2];
			aInputs[Id].m_TargetX = (int)aValues[3];
			aInputs[Id].m_TargetY = (int)aValues[4];
			continue;
		}
		else if(!strcmp(aWhat, "weapon"))
		{
			aInputs[Id].m_Fire = (int)aValues[0];
			aInputs[Id].m_NextWeapon = (int)aValues[1];
			aInputs[Id].m_PrevWeapon = (int)aValues[2];
			aInputs[Id].m_WantedWeapon = (int)aValues[3];
			continue;
		}
		else if(!strcmp(aWhat, "kill"))
		{
			if(pCharacter)
			{
				pGame->m_apPlayers[Id]->KillCharacter(WEAPON_SELF);
				pGame->m_apPlayers[Id]->Respawn();
			}
			continue;
		}
		else if(!strcmp(aWhat, "position"))
		{
			if(pCharacter)
				pCharacter->SetPosition(vec2(aValues[0], aValues[1]));
			continue;
		}
		else if(!strcmp(aWhat, "velocity"))
		{
			if(pCharacter)
				pCharacter->SetRawVelocity(vec2(aValues[0], aValues[1]));
			continue;
		}

		for(int i = 0; i < TEES; i++)
			pGame->OnClientPredictedEarlyInput(i, &aInputs[i]);
		((COpenServer *)pServer)->m_CurrentGameTick++;
		for(int i = 0; i < TEES; i++)
			pGame->OnClientPredictedInput(i, &aInputs[i]);
		pGame->OnTick();

		for(int i = 0; i < TEES; i++)
		{
			CCharacter *pChr = pGame->GetPlayerChar(i);
			if(!pChr)
			{
				Add(-1);
				continue;
			}
			const CCharacterCore Core = pChr->GetCore();
			Add(pChr->m_Pos);
			Add(Core.m_Pos);
			Add(Core.m_Vel);
			Add(Core.m_HookPos);
			Add(Core.m_HookDir);
			Add(Core.m_HookState);
			Add(Core.m_HookTick);
			Add(Core.HookedPlayer());
			Add(Core.m_Jumped);
			Add(Core.m_JumpedTotal);
			Add(Core.m_Jumps);
			Add(Core.m_Angle);
			Add(Core.m_Colliding);
			Add(Core.m_LeftWall);
			Add(Core.m_Solo);
			Add(Core.m_CollisionDisabled);
			Add(Core.m_HookHitDisabled);
			Add(Core.m_EndlessJump);
			Add(Core.m_EndlessHook);
			Add(pChr->m_FreezeTime);
			Add(Core.m_DeepFrozen);
			Add(Core.m_LiveFrozen);
			Add(pChr->m_TeleCheckpoint);
			const int State = pChr->m_DDRaceState == ERaceState::STARTED ? 1 : pChr->m_DDRaceState == ERaceState::FINISHED ? 3 : 0;
			Add(State);
			Add(State == 1 ? pChr->m_StartTime : 0);
			Add(Core.m_ActiveWeapon);
			int Got = 0;
			for(int w = 0; w < NUM_WEAPONS; w++)
				Got |= Core.m_aWeapons[w].m_Got << w;
			Add(Got);
			Add(pChr->m_ReloadTimer);
			Add(Core.m_Jetpack);
			Add(Core.m_HasTelegunGun << WEAPON_GUN | Core.m_HasTelegunGrenade << WEAPON_GRENADE | Core.m_HasTelegunLaser << WEAPON_LASER);
			Add(Core.m_HammerHitDisabled << WEAPON_HAMMER | Core.m_ShotgunHitDisabled << WEAPON_SHOTGUN |
				Core.m_GrenadeHitDisabled << WEAPON_GRENADE | Core.m_LaserHitDisabled << WEAPON_LASER);
			Add(Core.m_Ninja.m_CurrentMoveTime);
			Add(Core.m_Ninja.m_ActivationTick);
			if(Watch)
				printf("%d.%d pos %.0f %.0f vel %.4f %.4f freeze %d deep %d live %d jumped %d %d of %d checkpoint %d weapon %d reload %d ninja %d hash %016llx\n",
					pServer->Tick(), i, Core.m_Pos.x, Core.m_Pos.y, Core.m_Vel.x, Core.m_Vel.y, pChr->m_FreezeTime,
					Core.m_DeepFrozen, Core.m_LiveFrozen, Core.m_Jumped, Core.m_JumpedTotal, Core.m_Jumps, pChr->m_TeleCheckpoint,
					Core.m_ActiveWeapon, pChr->m_ReloadTimer, Core.m_Ninja.m_CurrentMoveTime, (unsigned long long)s_Hash);
		}
		// Doors are only a line to look at.
		std::vector<CEntity *> avpEntities[3];
		const int aTypes[3] = {CGameWorld::ENTTYPE_PROJECTILE, CGameWorld::ENTTYPE_LASER, CGameWorld::ENTTYPE_PICKUP};
		for(int t = 0; t < 3; t++)
		{
			CGameWorld::CEntityIterator Iterator(&pGame->m_World, aTypes[t]);
			while(CEntity *pEntity = Iterator.Next())
				if(!dynamic_cast<CDoor *>(pEntity))
					avpEntities[t].push_back(pEntity);
		}
		if(Watch)
			printf("%d.0 pos entities %d %d %d\n", pServer->Tick(), (int)avpEntities[0].size(), (int)avpEntities[1].size(), (int)avpEntities[2].size());
		for(int t = 0; t < 3; t++)
		{
			for(CEntity *pEntity : avpEntities[t])
			{
				Add(pEntity->m_Pos);
				if(t == 0)
				{
					auto *pProjectile = (CProjectile *)pEntity;
					Add(pProjectile->m_Direction);
					Add(pProjectile->m_StartTick);
				}
				if(Watch && t < 2)
					printf("%d.0 pos %s %.2f %.2f\n", pServer->Tick(), t ? "laser" : "bullet", pEntity->m_Pos.x, pEntity->m_Pos.y);
			}
		}
		for(auto &Switcher : pGame->Switchers())
			Add(Switcher.m_aStatus[0]);
	}
	if(!Watch)
		printf("%016llx\n", (unsigned long long)s_Hash);
	fflush(stdout);
	// Nothing in here is worth closing properly.
	_Exit(0);
}
