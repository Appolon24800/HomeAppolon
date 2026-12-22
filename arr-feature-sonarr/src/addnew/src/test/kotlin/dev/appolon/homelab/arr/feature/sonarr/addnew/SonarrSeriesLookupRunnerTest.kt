package dev.appolon.homelab.arr.feature.sonarr.addnew

import dev.appolon.homelab.arr.api.sonarr.SonarrLibraryApis
import dev.appolon.homelab.arr.core.ArrError
import dev.appolon.homelab.arr.core.ArrResult
import dev.appolon.homelab.arr.net.ArrJson
import kotlinx.coroutines.test.runTest
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import retrofit2.Retrofit
import retrofit2.converter.kotlinx.serialization.asConverterFactory

class SonarrSeriesLookupRunnerTest {
    @Test
    fun lookupUsesTheConfiguredBasePathAndDecodesResults() = runTest {
        val server = MockWebServer()
        server.start()
        try {
            val api = api(server)
            server.enqueue(
                MockResponse().setBody(
                    """[{"title":"Evan","status":"ended","seriesType":"standard"}]""",
                ),
            )

            val result = RetrofitSonarrSeriesLookupRunner(api).lookup("evan")

            assertEquals(listOf("Evan"), (result as ArrResult.Ok).value.map { it.title })
            val request = server.takeRequest()
            assertEquals("/sonarr/api/v3/series/lookup", request.requestUrl!!.encodedPath)
            assertEquals("evan", request.requestUrl!!.queryParameter("term"))
        } finally {
            server.shutdown()
        }
    }

    @Test
    fun malformedLookupResponseIsReportedAsParseError() = runTest {
        val server = MockWebServer()
        server.start()
        try {
            server.enqueue(MockResponse().setBody("[{\"title\":}"))

            val result = RetrofitSonarrSeriesLookupRunner(api(server)).lookup("evan")

            assertTrue(result is ArrResult.Err)
            assertTrue((result as ArrResult.Err).error is ArrError.Parse)
            server.takeRequest()
        } finally {
            server.shutdown()
        }
    }

    @Test
    fun unauthorizedLookupIsReportedAsAuthError() = runTest {
        val server = MockWebServer()
        server.start()
        try {
            server.enqueue(MockResponse().setResponseCode(401).setBody("unauthorized"))

            val result = RetrofitSonarrSeriesLookupRunner(api(server)).lookup("evan")

            assertEquals(ArrError.Auth(401), (result as ArrResult.Err).error)
            server.takeRequest()
        } finally {
            server.shutdown()
        }
    }

    private fun api(server: MockWebServer) = SonarrLibraryApis.series(
        Retrofit.Builder()
            .baseUrl(server.url("/sonarr/"))
            .addConverterFactory(ArrJson.asConverterFactory("application/json".toMediaType()))
            .build(),
    )
}
