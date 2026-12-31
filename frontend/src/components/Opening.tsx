import { useTranslation } from 'react-i18next'
import { Splash } from '@/components/ui/splash'
import words from '@/splash.json'

/** An id of its own: the mark's gradient is named, and ids are the page's. */
const MARK = __SPLASH_MARK__.replaceAll('{{id}}', 'opening-mark')

/**
 * What is on the screen until the server has said who is signed in.
 *
 * The page draws the same picture before this script arrives (`splashPage` in
 * `vite.config.ts`), and this takes it over without a pixel moving. The one
 * thing it adds is the line that says what is happening, in the person's
 * language, whose place the page holds.
 */
export function Opening() {
  const { t } = useTranslation()
  return (
    <Splash
      mark={<svg viewBox="0 0 100 100" aria-hidden dangerouslySetInnerHTML={{ __html: MARK }} />}
      name={words.name}
      status={t('common.loading')}
    />
  )
}
