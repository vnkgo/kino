#!/usr/bin/env node
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";
import {
  startMockEmbyCluster,
  MOCK_USER,
  MOCK_TOKENS,
  MOCK_OPENSUBTITLES,
  MOCK_WEBDAV,
  MOCK_TRAKT,
} from "./server.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));

async function run() {
  const cluster = await startMockEmbyCluster();
  try {
    const authA = {
      "X-Emby-Authorization": `MediaBrowser Client="NERV-Test", Device="TestPC", DeviceId="test-01", Version="1.0", Token="${MOCK_TOKENS.serverA}"`,
      "X-Emby-Token": MOCK_TOKENS.serverA,
    };
    const authB = {
      "X-Emby-Authorization": `MediaBrowser Client="NERV-Test", Device="TestPC", DeviceId="test-01", Version="1.0", Token="${MOCK_TOKENS.serverB}"`,
      "X-Emby-Token": MOCK_TOKENS.serverB,
    };

    // 1. Public info
    const infoA = await fetch(`${cluster.serverAUrl}/System/Info/Public`).then((r) => r.json());
    assert.equal(infoA.ServerName, "UHD 影院");
    const infoB = await fetch(`${cluster.serverBUrl}/System/Info/Public`).then((r) => r.json());
    assert.equal(infoB.ServerName, "Anime 动漫服");

    // 2. Auth enforcement (403 without token)
    const unauthViews = await fetch(`${cluster.serverAUrl}/Users/${MOCK_USER.userId}/Views`);
    assert.equal(unauthViews.status, 403);

    // 3. AuthenticateByName (401 bad pass, 200 valid pass)
    const badLogin = await fetch(`${cluster.serverAUrl}/Users/AuthenticateByName`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ Username: MOCK_USER.username, Pw: "wrong" }),
    });
    assert.equal(badLogin.status, 401);

    const okLogin = await fetch(`${cluster.serverAUrl}/Users/AuthenticateByName`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ Username: MOCK_USER.username, Pw: MOCK_USER.password }),
    });
    assert.equal(okLogin.status, 200);
    const loginJson = await okLogin.json();
    assert.equal(loginJson.AccessToken, MOCK_TOKENS.serverA);

    // 4. Views & Primary PNG cover (Server B has 18+ libraries by default)
    const viewsB = await fetch(`${cluster.serverBUrl}/Users/${MOCK_USER.userId}/Views`, { headers: authB }).then((r) => r.json());
    assert.ok(viewsB.Items.length >= 18, `Expected >= 18 libraries on Server B, got ${viewsB.Items.length}`);
    const imgRes = await fetch(`${cluster.serverBUrl}/Items/${viewsB.Items[0].Id}/Images/Primary`, { headers: authB });
    assert.equal(imgRes.status, 200);
    assert.equal(imgRes.headers.get("content-type"), "image/png");
    const imgBuf = Buffer.from(await imgRes.arrayBuffer());
    assert.deepEqual(imgBuf.subarray(0, 4), Buffer.from([0x89, 0x50, 0x4e, 0x47]));

    // 4b. Transparent RGBA PNG Logos & 404 fallback
    const parsePngAlphaStats = (pngBuf) => {
      assert.deepEqual(pngBuf.subarray(0, 8), Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]));
      let pos = 8;
      let width = 0;
      let height = 0;
      let colorType = 0;
      const idatParts = [];
      while (pos + 8 <= pngBuf.length) {
        const len = pngBuf.readUInt32BE(pos);
        const type = pngBuf.subarray(pos + 4, pos + 8).toString("ascii");
        const data = pngBuf.subarray(pos + 8, pos + 8 + len);
        if (type === "IHDR") {
          width = data.readUInt32BE(0);
          height = data.readUInt32BE(4);
          colorType = data[9];
        } else if (type === "IDAT") {
          idatParts.push(data);
        } else if (type === "IEND") {
          break;
        }
        pos += 12 + len;
      }
      assert.equal(colorType, 6, "Logo PNG must be RGBA (colorType=6)");
      const raw = zlib.inflateSync(Buffer.concat(idatParts));
      let transparentCount = 0;
      let opaqueCount = 0;
      for (let y = 0; y < height; y++) {
        const rowOff = y * (1 + width * 4);
        assert.equal(raw[rowOff], 0, "Expected filter type 0");
        for (let x = 0; x < width; x++) {
          const a = raw[rowOff + 1 + x * 4 + 3];
          if (a === 0) transparentCount++;
          else if (a >= 64) opaqueCount++;
        }
      }
      return { width, height, transparentCount, opaqueCount };
    };

    const logoEvaRes = await fetch(`${cluster.serverBUrl}/Items/ser-b-01/Images/Logo`, { headers: authB });
    assert.equal(logoEvaRes.status, 200);
    assert.equal(logoEvaRes.headers.get("content-type"), "image/png");
    const evaStats = parsePngAlphaStats(Buffer.from(await logoEvaRes.arrayBuffer()));
    assert.ok(evaStats.transparentCount > 1000 && evaStats.opaqueCount > 100, `Unexpected EVA logo alpha stats: ${JSON.stringify(evaStats)}`);

    const logoBrRes = await fetch(`${cluster.serverAUrl}/Items/mov-a-4k-01/Images/Logo`, { headers: authA });
    assert.equal(logoBrRes.status, 200);
    assert.equal(logoBrRes.headers.get("content-type"), "image/png");
    const brStats = parsePngAlphaStats(Buffer.from(await logoBrRes.arrayBuffer()));
    assert.ok(brStats.transparentCount > 1000 && brStats.opaqueCount > 100, `Unexpected Blade Runner logo alpha stats: ${JSON.stringify(brStats)}`);

    const serDetailB = await fetch(`${cluster.serverBUrl}/Users/${MOCK_USER.userId}/Items/ser-b-01`, { headers: authB }).then((r) => r.json());
    assert.equal(serDetailB.ImageTags?.Logo, "tag-logo-eva");
    const epDetailB = await fetch(`${cluster.serverBUrl}/Users/${MOCK_USER.userId}/Items/ep-b-01`, { headers: authB }).then((r) => r.json());
    assert.equal(epDetailB.ParentLogoItemId, "ser-b-01");
    assert.equal(epDetailB.ParentLogoImageTag, "tag-logo-eva");

    const noLogoRes1 = await fetch(`${cluster.serverAUrl}/Items/mov-a-dv-03/Images/Logo`, { headers: authA });
    assert.equal(noLogoRes1.status, 404);
    const noLogoRes2 = await fetch(`${cluster.serverAUrl}/Items/mov-a-1080p-04/Images/Logo`, { headers: authA });
    assert.equal(noLogoRes2.status, 404);

    // 5. Latest (top-level Array), Resume, NextUp
    const latestA = await fetch(`${cluster.serverAUrl}/Users/${MOCK_USER.userId}/Items/Latest`, { headers: authA }).then((r) => r.json());
    assert.ok(Array.isArray(latestA) && latestA.length >= 2);
    const nextUpB = await fetch(`${cluster.serverBUrl}/Shows/NextUp?UserId=${MOCK_USER.userId}`, { headers: authB }).then((r) => r.json());
    assert.ok(nextUpB.Items.some((i) => i.Id === "ep-b-02"));

    // 6. BoxSets, Genres, Years, PersonIds, Search
    const boxesA = await fetch(`${cluster.serverAUrl}/Users/${MOCK_USER.userId}/Items?IncludeItemTypes=BoxSet`, { headers: authA }).then((r) => r.json());
    assert.equal(boxesA.Items[0].Id, "box-a-01");
    const boxChildren = await fetch(`${cluster.serverAUrl}/Users/${MOCK_USER.userId}/Items?ParentId=box-a-01`, { headers: authA }).then((r) => r.json());
    assert.equal(boxChildren.Items.length, 2);

    const genresB = await fetch(`${cluster.serverBUrl}/Genres?UserId=${MOCK_USER.userId}`, { headers: authB }).then((r) => r.json());
    assert.ok(genresB.Items.some((g) => g.Name === "动画"));

    const personItems = await fetch(`${cluster.serverBUrl}/Users/${MOCK_USER.userId}/Items?PersonIds=person-b-dir`, { headers: authB }).then((r) => r.json());
    assert.ok(personItems.Items.some((i) => i.Id === "ser-b-01"));

    // 7. PlaybackInfo (multi-version) & Rich Detail Metadata + MediaSegments
    const detailA = await fetch(`${cluster.serverAUrl}/Users/${MOCK_USER.userId}/Items/mov-a-4k-01`, { headers: authA }).then((r) => r.json());
    assert.ok(detailA.PremiereDate && detailA.ProviderIds?.Tmdb === "335984" && detailA.ProviderIds?.Imdb === "tt1856101");
    assert.ok(detailA.UserData?.LastPlayedDate);

    const pbB = await fetch(`${cluster.serverBUrl}/Items/ep-b-01/PlaybackInfo?UserId=${MOCK_USER.userId}`, {
      method: "POST",
      headers: { ...authB, "Content-Type": "application/json" },
      body: JSON.stringify({}),
    }).then((r) => r.json());
    assert.equal(pbB.MediaSources.length, 2);
    assert.ok(pbB.MediaSources[0].Path);
    const streamsB0 = pbB.MediaSources[0].MediaStreams;
    assert.ok(streamsB0.filter((s) => s.Type === "Video").length >= 1);
    assert.ok(streamsB0.filter((s) => s.Type === "Audio").length >= 2);
    assert.ok(streamsB0.filter((s) => s.Type === "Subtitle").length >= 3);
    assert.ok(streamsB0.some((s) => s.IsExternal && s.Codec === "srt"));

    // Cross-server ProviderIds overlap (Other Sources & Federated Search)
    const crossMovB = await fetch(`${cluster.serverBUrl}/Users/${MOCK_USER.userId}/Items/mov-b-br2049`, { headers: authB }).then((r) => r.json());
    assert.equal(crossMovB.ProviderIds?.Tmdb, detailA.ProviderIds.Tmdb);
    const crossEpA = await fetch(`${cluster.serverAUrl}/Users/${MOCK_USER.userId}/Items/ep-a-eva-01`, { headers: authA }).then((r) => r.json());
    assert.equal(crossEpA.ProviderIds?.Tvdb, "11001");

    const segs = await fetch(`${cluster.serverBUrl}/Items/ep-b-01/MediaSegments`, { headers: authB }).then((r) => r.json());
    assert.equal(segs.Items.length, 2);
    const introTs = await fetch(`${cluster.serverBUrl}/Episode/ep-b-01/IntroTimestamps`, { headers: authB }).then((r) => r.json());
    assert.equal(introTs.IntroEnd, 3);

    // 8. HTTP 302 redirect & CDN 403-on-auth-header verification
    const streamRes = await fetch(
      `${cluster.serverBUrl}/emby/Videos/ep-b-01/stream.mkv?Static=true&MediaSourceId=ms-b-4k`,
      { headers: authB, redirect: "manual" }
    );
    assert.equal(streamRes.status, 302);
    const cdnLocation = streamRes.headers.get("location");
    assert.ok(cdnLocation && cdnLocation.startsWith(cluster.cdnUrl));

    // Must 403 if X-Emby-Token is forwarded
    const leakTokenRes = await fetch(cdnLocation, { headers: { "X-Emby-Token": MOCK_TOKENS.serverB } });
    assert.equal(leakTokenRes.status, 403);

    // Must 403 if X-Emby-Authorization is forwarded
    const leakAuthRes = await fetch(cdnLocation, { headers: { "X-Emby-Authorization": authB["X-Emby-Authorization"] } });
    assert.equal(leakAuthRes.status, 403);

    // Must 206 Partial Content when auth headers are stripped
    const cleanRangeRes = await fetch(cdnLocation, { headers: { Range: "bytes=0-1023" } });
    assert.equal(cleanRangeRes.status, 206);
    const rangeBuf = await cleanRangeRes.arrayBuffer();
    assert.equal(rangeBuf.byteLength, 1024);

    // 9. Stateful progress & favorite toggle
    const progRes = await fetch(`${cluster.serverBUrl}/Sessions/Playing/Progress`, {
      method: "POST",
      headers: { ...authB, "Content-Type": "application/json" },
      body: JSON.stringify({ ItemId: "ep-b-01", PositionTicks: 50_000_000 }),
    });
    assert.equal(progRes.status, 204);
    const updatedEp = await fetch(`${cluster.serverBUrl}/Users/${MOCK_USER.userId}/Items/ep-b-01`, { headers: authB }).then((r) => r.json());
    assert.equal(updatedEp.UserData.PlaybackPositionTicks, 50_000_000);

    const favRes = await fetch(`${cluster.serverAUrl}/Users/${MOCK_USER.userId}/FavoriteItems/mov-a-4k-02`, {
      method: "POST",
      headers: authA,
    });
    assert.equal(favRes.status, 200);
    assert.equal((await favRes.json()).IsFavorite, true);

    // 10. Mock DanDanPlay
    const ddpSearch = await fetch(`${cluster.dandanplayUrl}/api/v2/search/episodes?anime=EVA`).then((r) => r.json());
    assert.equal(ddpSearch.animes[0].animeId, 1001);
    const ddpComments = await fetch(`${cluster.dandanplayUrl}/api/v2/comment/100101`).then((r) => r.json());
    assert.ok(ddpComments.comments.length >= 4);

    // 10b. Emby Remote Subtitle Search & Download (both 204 + PlaybackInfo & 200 direct)
    const embySubList = await fetch(`${cluster.serverBUrl}/Items/ep-b-01/RemoteSearch/Subtitles/chi`, { headers: authB }).then((r) => r.json());
    assert.ok(Array.isArray(embySubList) && embySubList.length >= 2);
    const embySubDl204 = await fetch(`${cluster.serverBUrl}/Items/ep-b-01/RemoteSearch/Subtitles/${embySubList[0].Id}`, {
      method: "POST",
      headers: authB,
    });
    assert.equal(embySubDl204.status, 204);
    const pbAfterSub = await fetch(`${cluster.serverBUrl}/Items/ep-b-01/PlaybackInfo?UserId=${MOCK_USER.userId}`, {
      method: "POST",
      headers: { ...authB, "Content-Type": "application/json" },
      body: JSON.stringify({}),
    }).then((r) => r.json());
    const attachedSub = pbAfterSub.MediaSources[0].MediaStreams.find((s) => s.Title?.includes(embySubList[0].Id));
    assert.ok(attachedSub && attachedSub.DeliveryUrl);
    const attachedSubBytes = await fetch(`${cluster.serverBUrl}${attachedSub.DeliveryUrl}`, { headers: authB });
    assert.equal(attachedSubBytes.status, 200);
    assert.ok((await attachedSubBytes.text()).includes("[Script Info]"));

    const embySubDirect = await fetch(`${cluster.serverBUrl}/Items/ep-b-01/RemoteSearch/Subtitles/${embySubList[1].Id}?mode=direct`, {
      method: "POST",
      headers: authB,
    });
    assert.equal(embySubDirect.status, 200);
    assert.ok((await embySubDirect.text()).includes("OpenSubtitles SRT"));

    // 10c. Mock OpenSubtitles REST API v1 + CDN Api-Key strip check
    const osUnauth = await fetch(`${cluster.openSubtitlesUrl}/subtitles?query=EVA`);
    assert.equal(osUnauth.status, 401);
    const osSearch = await fetch(`${cluster.openSubtitlesUrl}/subtitles?query=Blade+Runner&languages=zh`, {
      headers: { "Api-Key": MOCK_OPENSUBTITLES.apiKey, Accept: "application/json" },
    }).then((r) => r.json());
    assert.ok(Array.isArray(osSearch.data) && osSearch.data.length >= 2);
    const fileId = osSearch.data[0].attributes.files[0].file_id;
    const osDl = await fetch(`${cluster.openSubtitlesUrl}/download`, {
      method: "POST",
      headers: { "Api-Key": MOCK_OPENSUBTITLES.apiKey, "Content-Type": "application/json" },
      body: JSON.stringify({ file_id: fileId }),
    }).then((r) => r.json());
    assert.ok(osDl.link && osDl.link.startsWith(cluster.cdnUrl));
    const osLeakRes = await fetch(osDl.link, { headers: { "Api-Key": MOCK_OPENSUBTITLES.apiKey } });
    assert.equal(osLeakRes.status, 403);
    const osCleanRes = await fetch(osDl.link);
    assert.equal(osCleanRes.status, 200);
    assert.ok((await osCleanRes.text()).includes("Mock OpenSubtitles SRT"));

    // 10d. Mock WebDAV Server (Basic Auth, OPTIONS, MKCOL 409/201/405, PUT, PROPFIND host-root href, GET, DELETE)
    const davNoAuth = await fetch(`${cluster.webdavUrl}/`, { method: "PROPFIND", headers: { Depth: "1" } });
    assert.equal(davNoAuth.status, 401);
    const davAuth = {
      Authorization: `Basic ${Buffer.from(`${MOCK_WEBDAV.username}:${MOCK_WEBDAV.password}`).toString("base64")}`,
    };
    const davOpts = await fetch(`${cluster.webdavUrl}/`, { method: "OPTIONS", headers: davAuth });
    assert.equal(davOpts.status, 200);
    const davConflict = await fetch(`${cluster.webdavUrl}/missing-parent/child`, { method: "MKCOL", headers: davAuth });
    assert.equal(davConflict.status, 409);
    const davMkcol = await fetch(`${cluster.webdavUrl}/nerv-cinema`, { method: "MKCOL", headers: davAuth });
    assert.equal(davMkcol.status, 201);
    const davMkcolDup = await fetch(`${cluster.webdavUrl}/nerv-cinema`, { method: "MKCOL", headers: davAuth });
    assert.equal(davMkcolDup.status, 405);

    const backupPayload = JSON.stringify({ format: "nerv-cinema-backup-v1", encrypted: false, servers: [] });
    const davPut = await fetch(`${cluster.webdavUrl}/nerv-cinema/nerv-backup-test.json`, {
      method: "PUT",
      headers: { ...davAuth, "Content-Type": "application/json" },
      body: backupPayload,
    });
    assert.equal(davPut.status, 201);
    const davProp = await fetch(`${cluster.webdavUrl}/nerv-cinema`, {
      method: "PROPFIND",
      headers: { ...davAuth, Depth: "1" },
    });
    assert.equal(davProp.status, 207);
    const propXml = await davProp.text();
    assert.ok(propXml.includes("<D:multistatus") && propXml.includes("<D:href>/dav/nerv-cinema/nerv-backup-test.json</D:href>"));
    const davGet = await fetch(`${cluster.webdavUrl}/nerv-cinema/nerv-backup-test.json`, { headers: davAuth });
    assert.equal(davGet.status, 200);
    assert.equal(await davGet.text(), backupPayload);
    const davDel = await fetch(`${cluster.webdavUrl}/nerv-cinema/nerv-backup-test.json`, { method: "DELETE", headers: davAuth });
    assert.equal(davDel.status, 204);

    // 10e. Mock Trakt API (Device Flow pending->authorized, users/me, token refresh, scrobble, sync/history)
    const devCodeRes = await fetch(`${cluster.traktUrl}/oauth/device/code`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ client_id: MOCK_TRAKT.clientId }),
    }).then((r) => r.json());
    assert.ok(devCodeRes.device_code && devCodeRes.user_code);

    const poll1 = await fetch(`${cluster.traktUrl}/oauth/device/token`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        code: devCodeRes.device_code,
        client_id: MOCK_TRAKT.clientId,
        client_secret: MOCK_TRAKT.clientSecret,
      }),
    });
    assert.equal(poll1.status, 400);
    assert.equal((await poll1.json()).error, "authorization_pending");

    const poll2 = await fetch(`${cluster.traktUrl}/oauth/device/token`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        code: devCodeRes.device_code,
        client_id: MOCK_TRAKT.clientId,
        client_secret: MOCK_TRAKT.clientSecret,
      }),
    });
    assert.equal(poll2.status, 200);
    const tokJson = await poll2.json();
    assert.equal(tokJson.access_token, MOCK_TRAKT.accessToken);

    const traktMe = await fetch(`${cluster.traktUrl}/users/me`, {
      headers: {
        Authorization: `Bearer ${tokJson.access_token}`,
        "trakt-api-key": MOCK_TRAKT.clientId,
      },
    }).then((r) => r.json());
    assert.equal(traktMe.username, MOCK_TRAKT.username);

    const refreshRes = await fetch(`${cluster.traktUrl}/oauth/token`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        grant_type: "refresh_token",
        client_id: MOCK_TRAKT.clientId,
        client_secret: MOCK_TRAKT.clientSecret,
        refresh_token: tokJson.refresh_token,
      }),
    }).then((r) => r.json());
    assert.ok(refreshRes.access_token && refreshRes.access_token !== tokJson.access_token);

    const scrobbleRes = await fetch(`${cluster.traktUrl}/scrobble/start`, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${refreshRes.access_token}`,
        "trakt-api-key": MOCK_TRAKT.clientId,
        "Content-Type": "application/json",
      },
      body: JSON.stringify({ movie: { title: "Blade Runner 2049", year: 2017 }, progress: 15.5 }),
    });
    assert.equal(scrobbleRes.status, 201);

    const histRes = await fetch(`${cluster.traktUrl}/sync/history`, {
      method: "POST",
      headers: {
        Authorization: `Bearer ${refreshRes.access_token}`,
        "trakt-api-key": MOCK_TRAKT.clientId,
        "Content-Type": "application/json",
      },
      body: JSON.stringify({ movies: [{ title: "Blade Runner 2049" }], episodes: [{ season: 1, number: 1 }] }),
    }).then((r) => r.json());
    assert.equal(histRes.added.movies, 1);
    assert.equal(histRes.added.episodes, 1);

    // 11. CLI standalone launch check (prints JSON without secrets)
    const cliChild = spawn(process.execPath, [path.join(__dirname, "server.mjs"), "--port-a=0", "--port-b=0", "--cdn-port=0", "--ddp-port=0", "--services-port=0"], {
      stdio: ["ignore", "pipe", "pipe"],
    });
    const stdoutLine = await new Promise((resolve, reject) => {
      let buf = "";
      const timer = setTimeout(() => reject(new Error("CLI startup timeout")), 5000);
      cliChild.stdout.on("data", (chunk) => {
        buf += chunk.toString("utf8");
        const nl = buf.indexOf("\n");
        if (nl >= 0) {
          clearTimeout(timer);
          resolve(buf.slice(0, nl).trim());
        }
      });
      cliChild.on("error", reject);
    });
    const cliJson = JSON.parse(stdoutLine);
    assert.ok(cliJson.serverAUrl && cliJson.serverBUrl && cliJson.cdnUrl);
    assert.ok(cliJson.servicesUrl && cliJson.openSubtitlesUrl && cliJson.webdavUrl && cliJson.traktUrl);
    for (const secret of [
      MOCK_USER.password,
      MOCK_TOKENS.serverA,
      MOCK_TOKENS.serverB,
      MOCK_OPENSUBTITLES.apiKey,
      MOCK_WEBDAV.password,
      MOCK_TRAKT.clientSecret,
      MOCK_TRAKT.accessToken,
      MOCK_TRAKT.refreshToken,
    ]) {
      assert.ok(!stdoutLine.includes(secret), `Secret leaked in CLI JSON: ${secret}`);
    }
    cliChild.kill("SIGTERM");

    // 12. Verify serverALibs: 18 option seeds 18+ libraries on Server A too
    const cluster18 = await startMockEmbyCluster({ serverALibs: 18 });
    try {
      const viewsA18 = await fetch(`${cluster18.serverAUrl}/Users/${MOCK_USER.userId}/Views`, { headers: authA }).then((r) => r.json());
      assert.ok(viewsA18.Items.length >= 18, `Expected >= 18 libraries on Server A with serverALibs=18, got ${viewsA18.Items.length}`);
    } finally {
      await cluster18.close();
    }

    console.log("ALL MOCK EMBY & CDN SELF-CHECKS PASSED:", JSON.stringify({
      stats: cluster.getStats(),
      cliJson,
    }));
  } finally {
    await cluster.close();
  }
}

run().catch((err) => {
  console.error(err);
  process.exit(1);
});
