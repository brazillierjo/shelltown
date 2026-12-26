// The host's own HTTPS requests (the forecast of Weather.swift): a session that keeps nothing and
// adds nothing of the person's to a request, and the one authentication challenge it answers. Foundation only, tested by
// tests/host/unit.
import Foundation

extension URLSessionConfiguration {
    /// Ephemeral, with no cookie (none kept, none sent), no cache and no stored credential: a request carries only what its
    /// caller sets, and each one asks the server again. `timeout` and `resource` bound the request and the whole transfer.
    static func privateEphemeral(timeout: TimeInterval, resource: TimeInterval) -> URLSessionConfiguration {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCache = nil
        configuration.urlCredentialStorage = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        configuration.timeoutIntervalForRequest = timeout
        configuration.timeoutIntervalForResource = resource
        return configuration
    }
}

extension URLSession.AuthChallengeDisposition {
    /// The server's certificate is checked as usual; any other challenge (a password, a client certificate) is refused.
    static func serverTrustOnly(_ challenge: URLAuthenticationChallenge) -> Self {
        challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust ? .performDefaultHandling : .cancelAuthenticationChallenge
    }
}
