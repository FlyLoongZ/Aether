import { beforeEach, describe, expect, it, vi } from 'vitest'

const { patchMock, postMock } = vi.hoisted(() => ({
  patchMock: vi.fn(),
  postMock: vi.fn(),
}))

vi.mock('@/api/client', () => ({
  default: {
    patch: patchMock,
    post: postMock,
  },
}))

import { meApi } from '@/api/me'

describe('meApi API key status', () => {
  beforeEach(() => {
    patchMock.mockReset()
    patchMock.mockResolvedValue({
      data: {
        id: 'user-key-1',
        is_active: false,
      },
    })
  })

  it('sends the desired disabled state in the patch body', async () => {
    await meApi.toggleApiKey('user-key-1', false)

    expect(patchMock).toHaveBeenCalledWith(
      '/api/users/me/api-keys/user-key-1',
      { is_active: false },
    )
  })
})

describe('meApi API key refresh', () => {
  beforeEach(() => {
    postMock.mockReset()
    postMock.mockResolvedValue({
      data: { id: 'user-key-1', key: 'sk-new', key_display: 'sk-n...', message: 'ok' },
    })
  })

  it('posts to the refresh endpoint and returns the new plaintext once', async () => {
    const result = await meApi.refreshApiKey('user-key-1')

    expect(postMock).toHaveBeenCalledWith('/api/users/me/api-keys/user-key-1/refresh')
    expect(result.key).toBe('sk-new')
  })
})
