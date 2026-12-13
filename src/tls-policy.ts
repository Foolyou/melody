export const kem = 'X25519MLKEM768'

export function tlsPolicy(requirePQ = true) {
  return {
    minVersion: 'TLSv1.3' as const,
    ecdhCurve: requirePQ ? kem : kem + ':P-384:X25519:P-256',
    honorCipherOrder: true,
  }
}
