"""The skins of the UI: 'classic', the original one, and 'new'.

The switcher adds ?skin=... to the address of the page, and a cookie keeps the choice"""
from django.utils.cache import patch_vary_headers

SKIN_CLASSIC = 'classic'
SKIN_NEW = 'new'
SKINS = ((SKIN_CLASSIC, 'Classic'), (SKIN_NEW, 'New'))

SKIN_COOKIE = 'pt_skin'
SKIN_COOKIE_SEC = 365 * 24 * 60 * 60


def _pt_known_skin(name):
    return name if name in dict(SKINS) else None


def pt_get_skin(request):
    return _pt_known_skin(request.GET.get('skin')) or _pt_known_skin(request.COOKIES.get(SKIN_COOKIE)) or SKIN_CLASSIC


def pt_save_skin(request, response):
    """Remembers the skin that the user has selected with this request"""
    skin = _pt_known_skin(request.GET.get('skin'))
    if skin and skin != request.COOKIES.get(SKIN_COOKIE):
        response.set_cookie(SKIN_COOKIE, skin, max_age=SKIN_COOKIE_SEC, samesite='Lax')
    patch_vary_headers(response, ['Cookie'])  # both skins have the same addresses
    return response
