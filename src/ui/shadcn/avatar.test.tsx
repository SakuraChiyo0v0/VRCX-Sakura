// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';

import { Avatar, AvatarFallback, AvatarImage } from './avatar';

afterEach(cleanup);

it('loads the avatar in place with a fallback that stops pulsing on failure', () => {
    render(
        <Avatar>
            <AvatarImage src="player.webp" alt="Player" loading="lazy" />
            <AvatarFallback>P</AvatarFallback>
        </Avatar>
    );
    const avatar = screen.getByAltText('Player');
    expect(avatar.getAttribute('aria-hidden')).toBe('true');
    expect(avatar.classList.contains('invisible')).toBe(true);
    expect(screen.getByText('P').className).toContain(
        'motion-safe:animate-pulse'
    );
    fireEvent.error(avatar);
    expect(screen.getByText('P').className).not.toContain('animate-pulse');
    expect(avatar.getAttribute('aria-hidden')).toBe('true');
    expect(avatar.classList.contains('invisible')).toBe(true);
    fireEvent.load(avatar);
    expect(screen.queryByText('P')).toBeNull();
    expect(avatar.classList.contains('invisible')).toBe(false);
    expect(screen.getByRole('img', { name: 'Player' })).toBe(avatar);
});
